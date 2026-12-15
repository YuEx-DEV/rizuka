use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, TranslateMessage, WM_APP, WM_QUIT,
};

const WM_APP_RELOAD_HOTKEYS: u32 = WM_APP + 1;

/// Aksi yang dipicu oleh tombol pintas global (*RegisterHotKey* Windows).
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum HotkeyAction {
    TriggerPad(u32),
    StopAllSounds,
    MicHoldKey,
}

/// Pengelola tombol pintas global di luar jendela aplikasi (aman untuk game anti-cheat
/// karena memakai API resmi `RegisterHotKey` Windows, bukan low-level hook).
pub struct GlobalHotkeyService {
    msg_thread_id: u32,
    reload_tx: mpsc::SyncSender<Vec<(HotKey, HotkeyAction)>>,
    stop_flag: Arc<AtomicBool>,
    msg_thread: Option<JoinHandle<()>>,
    dispatch_thread: Option<JoinHandle<()>>,
}

impl GlobalHotkeyService {
    /// Memulai layanan hotkey global dan memanggil `on_event` di background setiap kali
    /// tombol pintas ditekan atau dilepas.
    pub fn start<F>(
        initial_bindings: Vec<(HotKey, HotkeyAction)>,
        on_event: F,
    ) -> Result<(Self, Vec<String>), String>
    where
        F: Fn(HotkeyAction, HotKeyState) + Send + Sync + 'static,
    {
        let action_map = Arc::new(Mutex::new(HashMap::<u32, HotkeyAction>::new()));
        let (reload_tx, reload_rx) = mpsc::sync_channel::<Vec<(HotKey, HotkeyAction)>>(16);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(u32, Vec<String>), String>>(1);

        let map_for_msg = Arc::clone(&action_map);
        let msg_thread = thread::Builder::new()
            .name("rizuka-hotkey-win32".to_string())
            .spawn(move || {
                hotkey_message_loop(initial_bindings, map_for_msg, reload_rx, ready_tx);
            })
            .map_err(|e| e.to_string())?;

        let (msg_thread_id, warnings) = ready_rx
            .recv()
            .map_err(|e| format!("Gagal memulai thread hotkey: {e}"))??;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_for_dispatch = Arc::clone(&stop_flag);
        let map_for_dispatch = Arc::clone(&action_map);
        let callback = Arc::new(on_event);

        let dispatch_thread = thread::Builder::new()
            .name("rizuka-hotkey-dispatch".to_string())
            .spawn(move || {
                let receiver = GlobalHotKeyEvent::receiver();
                while !stop_for_dispatch.load(Ordering::Acquire) {
                    match receiver.recv_timeout(Duration::from_millis(80)) {
                        Ok(ev) => {
                            let act = map_for_dispatch
                                .lock()
                                .ok()
                                .and_then(|m| m.get(&ev.id).copied());
                            if let Some(action) = act {
                                callback(action, ev.state);
                            }
                        }
                        Err(err) if err.is_timeout() => {}
                        Err(_) => break,
                    }
                }
            })
            .map_err(|e| e.to_string())?;

        Ok((
            Self {
                msg_thread_id,
                reload_tx,
                stop_flag,
                msg_thread: Some(msg_thread),
                dispatch_thread: Some(dispatch_thread),
            },
            warnings,
        ))
    }

    /// Mengganti seluruh daftar hotkey yang terdaftar secara dinamis.
    pub fn update_bindings(&self, bindings: Vec<(HotKey, HotkeyAction)>) {
        if self.reload_tx.try_send(bindings).is_ok() {
            unsafe {
                let _ = PostThreadMessageW(
                    self.msg_thread_id,
                    WM_APP_RELOAD_HOTKEYS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if self.msg_thread_id != 0 {
            unsafe {
                let _ = PostThreadMessageW(self.msg_thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(h) = self.dispatch_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.msg_thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for GlobalHotkeyService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn hotkey_message_loop(
    initial_bindings: Vec<(HotKey, HotkeyAction)>,
    action_map: Arc<Mutex<HashMap<u32, HotkeyAction>>>,
    reload_rx: mpsc::Receiver<Vec<(HotKey, HotkeyAction)>>,
    ready_tx: mpsc::SyncSender<Result<(u32, Vec<String>), String>>,
) {
    let manager = match GlobalHotKeyManager::new() {
        Ok(m) => m,
        Err(e) => {
            let _ = ready_tx.send(Err(format!("Gagal inisialisasi GlobalHotKeyManager: {e}")));
            return;
        }
    };

    let mut registered: Vec<HotKey> = Vec::new();
    let initial_warnings = apply_bindings(&manager, &initial_bindings, &mut registered, &action_map);
    let tid = unsafe { GetCurrentThreadId() };
    let _ = ready_tx.send(Ok((tid, initial_warnings)));

    let mut msg = MSG::default();
    loop {
        let res = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if res.0 <= 0 {
            break;
        }
        if msg.message == WM_APP_RELOAD_HOTKEYS {
            let mut latest = None;
            while let Ok(b) = reload_rx.try_recv() {
                latest = Some(b);
            }
            if let Some(bindings) = latest {
                let _ = apply_bindings(&manager, &bindings, &mut registered, &action_map);
            }
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    let _ = manager.unregister_all(&registered);
}

fn apply_bindings(
    manager: &GlobalHotKeyManager,
    bindings: &[(HotKey, HotkeyAction)],
    registered: &mut Vec<HotKey>,
    action_map: &Arc<Mutex<HashMap<u32, HotkeyAction>>>,
) -> Vec<String> {
    if !registered.is_empty() {
        let _ = manager.unregister_all(registered);
        registered.clear();
    }

    let mut new_map = HashMap::new();
    let mut warnings = Vec::new();

    for &(hotkey, action) in bindings {
        match manager.register(hotkey) {
            Ok(()) => {
                registered.push(hotkey);
                new_map.insert(hotkey.id(), action);
            }
            Err(e) => {
                warnings.push(format!("Hotkey '{hotkey}' sudah dipakai program lain ({e})"));
            }
        }
    }

    if let Ok(mut guard) = action_map.lock() {
        *guard = new_map;
    }
    warnings
}
