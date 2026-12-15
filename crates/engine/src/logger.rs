use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Peran aliran audio untuk pencatatan log bebas-alokasi.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum AudioRole {
    MicIn1,
    AppIn2,
    MonitorOut1,
    VirtualOut2,
}

impl AudioRole {
    pub fn as_str(self) -> &'static str {
        match self {
            AudioRole::MicIn1 => "IN1-Mic",
            AudioRole::AppIn2 => "IN2-App",
            AudioRole::MonitorOut1 => "OUT1-Monitor",
            AudioRole::VirtualOut2 => "OUT2-VirtualMic",
        }
    }
}

/// Peristiwa ringan (`Copy`) yang boleh dikirim langsung dari audio thread
/// melalui antrean lock-free tanpa alokasi memori.
#[derive(Copy, Clone, Debug)]
pub enum AudioLogEvent {
    StreamStarted { role: AudioRole, sample_rate: u32, channels: u16 },
    StreamStopped { role: AudioRole },
    StreamError { role: AudioRole, code: i32 },
    DeviceDisconnected { role: AudioRole },
    Reconnecting { role: AudioRole },
    MmcssFailed { role: AudioRole, code: i32 },
    Overrun { role: AudioRole, dropped_frames: u32 },
    Underrun { role: AudioRole, missing_frames: u32 },
}

/// Pengirim log non-blocking untuk thread audio (SPSC lock-free).
pub type AudioLogProducer = rtrb::Producer<AudioLogEvent>;

/// Pengelola thread logger latar belakang yang menulis ke `%APPDATA%\Rizuka\log.txt`.
pub struct EngineLogger {
    stop_flag: Arc<AtomicBool>,
    msg_tx: mpsc::SyncSender<String>,
    handle: Option<JoinHandle<()>>,
    log_path: PathBuf,
}

impl EngineLogger {
    /// Memulai logger dengan daftar consumer lock-free dari tiap thread audio.
    pub fn start(consumers: Vec<rtrb::Consumer<AudioLogEvent>>) -> Self {
        let log_path = resolve_log_path();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let (msg_tx, msg_rx) = mpsc::sync_channel::<String>(256);
        let path_clone = log_path.clone();

        let handle = thread::Builder::new()
            .name("rizuka-logger".to_string())
            .spawn(move || {
                logger_thread_loop(path_clone, stop_clone, msg_rx, consumers);
            })
            .ok();

        Self {
            stop_flag,
            msg_tx,
            handle,
            log_path,
        }
    }

    pub fn log_path(&self) -> &PathBuf {
        &self.log_path
    }

    /// Mengirim pesan log dari thread non-audio (aman dipanggil dari UI/main thread).
    pub fn info(&self, message: impl Into<String>) {
        let _ = self.msg_tx.try_send(message.into());
    }
}

impl Drop for EngineLogger {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Mengirim event ke antrean lock-free secara aman dari audio thread (mengabaikan jika penuh).
#[inline]
pub fn push_audio_event(producer: &mut AudioLogProducer, event: AudioLogEvent) {
    let _ = producer.push(event);
}

fn resolve_log_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Rizuka").join("log.txt")
}

fn write_log_line(file: &mut Option<std::fs::File>, line: &str) {
    if let Some(f) = file {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{secs}] {line}");
    }
}

fn logger_thread_loop(
    log_path: PathBuf,
    stop_flag: Arc<AtomicBool>,
    msg_rx: mpsc::Receiver<String>,
    mut consumers: Vec<rtrb::Consumer<AudioLogEvent>>,
) {
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    // Pangkas log lama jika ukurannya sudah melebihi 2 MB agar disk tetap hemat.
    if let Ok(meta) = fs::metadata(&log_path)
        && meta.len() > 2 * 1024 * 1024
    {
        let _ = fs::write(&log_path, b"--- Log direset (ukuran > 2 MB) ---\n");
    }

    let mut file = OpenOptions::new().create(true).append(true).open(&log_path).ok();

    loop {
        let mut did_work = false;

        while let Ok(msg) = msg_rx.try_recv() {
            write_log_line(&mut file, &msg);
            did_work = true;
        }

        for consumer in &mut consumers {
            while let Ok(ev) = consumer.pop() {
                did_work = true;
                match ev {
                    AudioLogEvent::StreamStarted {
                        role,
                        sample_rate,
                        channels,
                    } => {
                        write_log_line(
                            &mut file,
                            &format!(
                                "{}: stream aktif ({} Hz, {} ch)",
                                role.as_str(),
                                sample_rate,
                                channels
                            ),
                        );
                    }
                    AudioLogEvent::StreamStopped { role } => {
                        write_log_line(&mut file, &format!("{}: stream berhenti", role.as_str()));
                    }
                    AudioLogEvent::StreamError { role, code } => {
                        write_log_line(
                            &mut file,
                            &format!(
                                "{}: error stream (HRESULT/kode: 0x{:08X})",
                                role.as_str(),
                                code as u32
                            ),
                        );
                    }
                    AudioLogEvent::DeviceDisconnected { role } => {
                        write_log_line(
                            &mut file,
                            &format!("{}: perangkat terputus", role.as_str()),
                        );
                    }
                    AudioLogEvent::Reconnecting { role } => {
                        write_log_line(
                            &mut file,
                            &format!("{}: mencoba sambung ulang...", role.as_str()),
                        );
                    }
                    AudioLogEvent::MmcssFailed { role, code } => {
                        write_log_line(
                            &mut file,
                            &format!(
                                "{}: peringatan MMCSS Pro Audio gagal (0x{:08X})",
                                role.as_str(),
                                code as u32
                            ),
                        );
                    }
                    AudioLogEvent::Overrun {
                        role,
                        dropped_frames,
                    } => {
                        write_log_line(
                            &mut file,
                            &format!(
                                "{}: buffer penuh, membuang {} frame lama untuk menjaga delay",
                                role.as_str(),
                                dropped_frames
                            ),
                        );
                    }
                    AudioLogEvent::Underrun {
                        role,
                        missing_frames,
                    } => {
                        write_log_line(
                            &mut file,
                            &format!(
                                "{}: underrun {} frame (diisi diam)",
                                role.as_str(),
                                missing_frames
                            ),
                        );
                    }
                }
            }
        }

        if let Some(ref mut f) = file
            && did_work
        {
            let _ = f.flush();
        }

        if stop_flag.load(Ordering::Acquire) {
            // Kuras sisa pesan sebelum keluar.
            while let Ok(msg) = msg_rx.try_recv() {
                write_log_line(&mut file, &msg);
            }
            for consumer in &mut consumers {
                while let Ok(ev) = consumer.pop() {
                    write_log_line(&mut file, &format!("{:?}", ev));
                }
            }
            if let Some(ref mut f) = file {
                let _ = f.flush();
            }
            break;
        }

        thread::sleep(Duration::from_millis(50));
    }
}
