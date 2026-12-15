use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{
    AVRT_PRIORITY_HIGH, AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
    AvSetMmThreadPriority, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW,
    SetWaitableTimer, TIMER_ALL_ACCESS, WaitForSingleObject,
};
use windows::core::{PCWSTR, w};

/// Penjaga RAII untuk mendaftarkan thread audio ke Windows MMCSS ("Pro Audio")
/// agar mendapat prioritas penjadwalan real-time dan otomatis dilepas saat selesai.
pub struct MmcssGuard {
    handle: Option<HANDLE>,
}

impl MmcssGuard {
    /// Mendaftarkan thread aktif ke grup tugas `"Pro Audio"` dengan prioritas tinggi.
    pub fn enter_pro_audio() -> Result<Self, i32> {
        let mut task_index = 0u32;
        let handle = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index) }
            .map_err(|e| e.code().0)?;

        let _ = unsafe { AvSetMmThreadPriority(handle, AVRT_PRIORITY_HIGH) };
        Ok(Self {
            handle: Some(handle),
        })
    }
}

impl Drop for MmcssGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
        }
    }
}

/// Timer berkala beresolusi tinggi untuk menggerakkan detak mixer di Windows.
pub struct HighResPeriodicTimer {
    handle: HANDLE,
}

impl HighResPeriodicTimer {
    pub fn new(period_ms: u32) -> Option<Self> {
        let handle = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
            .or_else(|_| CreateWaitableTimerExW(None, PCWSTR::null(), 0, TIMER_ALL_ACCESS.0))
        }
        .ok()?;

        let due_100ns = -(period_ms as i64 * 10_000);
        let ok =
            unsafe { SetWaitableTimer(handle, &due_100ns, period_ms as i32, None, None, false) };
        if ok.is_err() {
            let _ = unsafe { CloseHandle(handle) };
            return None;
        }
        Some(Self { handle })
    }

    pub fn wait(&self, timeout_ms: u32) {
        let _ = unsafe { WaitForSingleObject(self.handle, timeout_ms) };
    }
}

impl Drop for HighResPeriodicTimer {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.handle) };
    }
}
