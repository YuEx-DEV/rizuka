use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use wasapi::{AudioClient, Direction, SampleType, StreamMode, WasapiError, WaveFormat};

use crate::TARGET_SAMPLE_RATE;
use crate::app_discovery::{
    find_target_root_pids, is_process_alive, is_process_loopback_supported,
};
use crate::buffer_mode::BufferMode;
use crate::capture::bytes_to_stereo_frames;
use crate::device::ensure_com_mta;
use crate::logger::{AudioLogEvent, AudioLogProducer, AudioRole, push_audio_event};
use crate::mixer::{EngineTelemetry, MixerParams};
use crate::mmcss::{HighResPeriodicTimer, MmcssGuard};
use crate::resampler::AdaptiveRingResampler;
use crate::virtual_out::StereoFrame;

/// Ukuran scratch buffer tetap untuk Process Loopback (jangan gunakan `get_buffer_size()`
/// karena Process Loopback API mengembalikan nilai dummy sangat besar).
const LOOPBACK_SCRATCH_FRAMES: usize = 16_384;

/// Pengendali slot IN 2 (Penangkapan suara aplikasi pilihan) berbasis Windows Process Loopback.
pub struct AppLoopbackHandle {
    supported: bool,
    selected_tx: mpsc::SyncSender<Vec<String>>,
    has_targets: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    scanner_thread: Option<JoinHandle<()>>,
    mixer_thread: Option<JoinHandle<()>>,
}

impl AppLoopbackHandle {
    /// Memulai pengelola IN 2. Jika versi Windows di bawah 2004, tidak memulai thread apa pun
    /// dan menandai `is_supported() == false`.
    pub fn start(
        initial_exes: Vec<String>,
        buffer_mode: BufferMode,
        params: Arc<MixerParams>,
        telemetry: Arc<EngineTelemetry>,
        app_tx: rtrb::Producer<StereoFrame>,
        mut log_tx: AudioLogProducer,
    ) -> Result<Self, std::io::Error> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let has_targets = Arc::new(AtomicBool::new(!initial_exes.is_empty()));
        let (selected_tx, selected_rx) = mpsc::sync_channel::<Vec<String>>(32);

        if !is_process_loopback_supported() {
            telemetry.app_connected.store(false, Ordering::Release);
            return Ok(Self {
                supported: false,
                selected_tx,
                has_targets,
                stop_flag,
                scanner_thread: None,
                mixer_thread: None,
            });
        }

        let (add_tx, add_rx) = rtrb::RingBuffer::<ActiveWorkerConsumer>::new(32);
        let (drop_tx, drop_rx) = rtrb::RingBuffer::<ActiveWorkerConsumer>::new(32);
        let worker_count = Arc::new(AtomicUsize::new(0));

        let scan_stop = Arc::clone(&stop_flag);
        let scan_has = Arc::clone(&has_targets);
        let scan_tel = Arc::clone(&telemetry);
        let scan_wcount = Arc::clone(&worker_count);

        let scanner_thread = thread::Builder::new()
            .name("rizuka-in2-scanner".to_string())
            .spawn(move || {
                scanner_loop(
                    initial_exes,
                    buffer_mode,
                    selected_rx,
                    scan_stop,
                    scan_has,
                    scan_tel,
                    scan_wcount,
                    add_tx,
                    drop_rx,
                    &mut log_tx,
                );
            })?;

        let mix_stop = Arc::clone(&stop_flag);
        let mix_has = Arc::clone(&has_targets);

        let mixer_thread = thread::Builder::new()
            .name("rizuka-in2-app".to_string())
            .spawn(move || {
                app_aggregator_loop(
                    buffer_mode,
                    mix_stop,
                    mix_has,
                    params,
                    add_rx,
                    drop_tx,
                    app_tx,
                );
            })?;

        Ok(Self {
            supported: true,
            selected_tx,
            has_targets,
            stop_flag,
            scanner_thread: Some(scanner_thread),
            mixer_thread: Some(mixer_thread),
        })
    }

    pub fn is_supported(&self) -> bool {
        self.supported
    }

    /// Memperbarui daftar nama `.exe` yang ingin ditangkap suaranya.
    pub fn set_selected_exes(&self, exes: Vec<String>) {
        self.has_targets.store(!exes.is_empty(), Ordering::Release);
        let _ = self.selected_tx.try_send(exes);
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(h) = self.mixer_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.scanner_thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for AppLoopbackHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

struct ActiveWorkerConsumer {
    pid: u32,
    consumer: rtrb::Consumer<StereoFrame>,
    resampler: AdaptiveRingResampler,
    remove_flag: Arc<AtomicBool>,
    alive_flag: Arc<AtomicBool>,
}

struct SpawnedWorker {
    exe_lower: String,
    stop_flag: Arc<AtomicBool>,
    alive_flag: Arc<AtomicBool>,
    join_handle: JoinHandle<()>,
}

#[allow(clippy::too_many_arguments)]
fn scanner_loop(
    initial_exes: Vec<String>,
    buffer_mode: BufferMode,
    selected_rx: mpsc::Receiver<Vec<String>>,
    stop_flag: Arc<AtomicBool>,
    has_targets: Arc<AtomicBool>,
    telemetry: Arc<EngineTelemetry>,
    worker_count: Arc<AtomicUsize>,
    mut add_tx: rtrb::Producer<ActiveWorkerConsumer>,
    mut drop_rx: rtrb::Consumer<ActiveWorkerConsumer>,
    log_tx: &mut AudioLogProducer,
) {
    ensure_com_mta();
    let mut selected_exes: Vec<String> = initial_exes
        .into_iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let mut active_workers: HashMap<u32, SpawnedWorker> = HashMap::new();

    let tick_ms = buffer_mode.mixer_tick_ms();
    let block_frames = ((TARGET_SAMPLE_RATE as usize * tick_ms as usize) / 1000).max(128);
    let target_fill_frames =
        ((TARGET_SAMPLE_RATE as usize * buffer_mode.ring_target_ms() as usize) / 1000)
            .max(block_frames);

    while !stop_flag.load(Ordering::Acquire) {
        let mut selection_changed = false;
        while let Ok(new_list) = selected_rx.try_recv() {
            selected_exes = new_list
                .into_iter()
                .map(|s| s.to_ascii_lowercase())
                .collect();
            has_targets.store(!selected_exes.is_empty(), Ordering::Release);
            selection_changed = true;
        }

        // Bersihkan worker yang sudah dibuang oleh aggregator thread (join di luar audio thread).
        while let Ok(retired) = drop_rx.pop() {
            let pid = retired.pid;
            drop(retired);
            if let Some(w) = active_workers.remove(&pid) {
                w.stop_flag.store(true, Ordering::Release);
                let _ = w.join_handle.join();
            }
        }

        // Hentikan worker yang prosesnya mati atau tidak lagi dipilih oleh user.
        let dead_or_unselected: Vec<u32> = active_workers
            .iter()
            .filter(|(_, w)| {
                !w.alive_flag.load(Ordering::Acquire)
                    || !selected_exes.iter().any(|e| e == &w.exe_lower)
            })
            .map(|(&pid, _)| pid)
            .collect();

        for pid in dead_or_unselected {
            if let Some(w) = active_workers.get(&pid) {
                w.stop_flag.store(true, Ordering::Release);
            }
        }

        // Cari proses aktif yang cocok dengan daftar `.exe` yang diingat user.
        if !selected_exes.is_empty() {
            let targets = find_target_root_pids(&selected_exes);
            for (exe_lower, root_pid) in targets {
                if active_workers.contains_key(&root_pid) || add_tx.slots() == 0 {
                    continue;
                }

                let ring_cap = (TARGET_SAMPLE_RATE as usize / 5).max(8192);
                let (prod, cons) = rtrb::RingBuffer::<StereoFrame>::new(ring_cap);
                let w_stop = Arc::new(AtomicBool::new(false));
                let w_alive = Arc::new(AtomicBool::new(true));

                let thread_stop = Arc::clone(&w_stop);
                let thread_alive = Arc::clone(&w_alive);
                let global_stop = Arc::clone(&stop_flag);

                let Ok(handle) = thread::Builder::new()
                    .name(format!("rizuka-in2-p{root_pid}"))
                    .spawn(move || {
                        process_loopback_worker(
                            root_pid,
                            prod,
                            thread_stop,
                            global_stop,
                            thread_alive,
                        );
                    })
                else {
                    continue;
                };

                // Alokasikan resampler di thread scanner (bukan audio thread real-time).
                let resampler = AdaptiveRingResampler::new(
                    TARGET_SAMPLE_RATE,
                    TARGET_SAMPLE_RATE,
                    block_frames * 2,
                    target_fill_frames,
                );

                let consumer_slot = ActiveWorkerConsumer {
                    pid: root_pid,
                    consumer: cons,
                    resampler,
                    remove_flag: Arc::clone(&w_stop),
                    alive_flag: Arc::clone(&w_alive),
                };

                if add_tx.push(consumer_slot).is_ok() {
                    active_workers.insert(
                        root_pid,
                        SpawnedWorker {
                            exe_lower,
                            stop_flag: w_stop,
                            alive_flag: w_alive,
                            join_handle: handle,
                        },
                    );
                    push_audio_event(
                        log_tx,
                        AudioLogEvent::StreamStarted {
                            role: AudioRole::AppIn2,
                            sample_rate: TARGET_SAMPLE_RATE,
                            channels: 2,
                        },
                    );
                } else {
                    w_stop.store(true, Ordering::Release);
                    let _ = handle.join();
                }
            }
        }

        let count = active_workers.len();
        worker_count.store(count, Ordering::Relaxed);
        telemetry
            .app_connected
            .store(count > 0 && !selected_exes.is_empty(), Ordering::Release);

        if !selection_changed {
            if selected_exes.is_empty() && active_workers.is_empty() {
                if let Ok(new_list) = selected_rx.recv_timeout(Duration::from_millis(250)) {
                    selected_exes = new_list
                        .into_iter()
                        .map(|s| s.to_ascii_lowercase())
                        .collect();
                    has_targets.store(!selected_exes.is_empty(), Ordering::Release);
                }
            } else {
                for _ in 0..8 {
                    if stop_flag.load(Ordering::Acquire) {
                        break;
                    }
                    if let Ok(new_list) = selected_rx.recv_timeout(Duration::from_millis(80)) {
                        selected_exes = new_list
                            .into_iter()
                            .map(|s| s.to_ascii_lowercase())
                            .collect();
                        has_targets.store(!selected_exes.is_empty(), Ordering::Release);
                        break;
                    }
                }
            }
        }
    }

    for (_, w) in active_workers {
        w.stop_flag.store(true, Ordering::Release);
        let _ = w.join_handle.join();
    }
    while let Ok(retired) = drop_rx.pop() {
        drop(retired);
    }
    telemetry.app_connected.store(false, Ordering::Release);
}

fn process_loopback_worker(
    target_pid: u32,
    mut audio_tx: rtrb::Producer<StereoFrame>,
    worker_stop: Arc<AtomicBool>,
    global_stop: Arc<AtomicBool>,
    alive_flag: Arc<AtomicBool>,
) {
    ensure_com_mta();

    let mut audio_client = match AudioClient::new_application_loopback_client(target_pid, true) {
        Ok(c) => c,
        Err(_) => {
            alive_flag.store(false, Ordering::Release);
            return;
        }
    };

    let desired_format = WaveFormat::new(
        32,
        32,
        SampleType::Float,
        TARGET_SAMPLE_RATE as usize,
        2,
        None,
    );
    let bytes_per_frame = desired_format.get_blockalign() as usize;
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: 0,
    };

    if audio_client
        .initialize_client(&desired_format, Direction::Capture, mode, None)
        .is_err()
    {
        alive_flag.store(false, Ordering::Release);
        return;
    }

    let Ok(h_event) = audio_client.set_get_eventhandle() else {
        alive_flag.store(false, Ordering::Release);
        return;
    };
    let Ok(capture_client) = audio_client.get_audiocaptureclient() else {
        alive_flag.store(false, Ordering::Release);
        return;
    };

    let mut scratch_bytes = vec![0u8; LOOPBACK_SCRATCH_FRAMES * bytes_per_frame];
    let mut scratch_frames = vec![StereoFrame::default(); LOOPBACK_SCRATCH_FRAMES];

    let _mmcss = MmcssGuard::enter_pro_audio().ok();

    if audio_client.start_stream().is_err() {
        alive_flag.store(false, Ordering::Release);
        return;
    }

    let mut timeout_count = 0u32;

    loop {
        if worker_stop.load(Ordering::Acquire) || global_stop.load(Ordering::Acquire) {
            break;
        }

        match h_event.wait_for_event(100) {
            Ok(()) => timeout_count = 0,
            Err(WasapiError::EventTimeout) => {
                timeout_count += 1;
                if timeout_count >= 5 {
                    timeout_count = 0;
                    // Timeout saat proses masih hidup berarti aplikasi sedang hening/pause.
                    if !is_process_alive(target_pid) {
                        break;
                    }
                }
                continue;
            }
            Err(_) => break,
        }

        while let Ok(Some(next_frames)) = capture_client.get_next_packet_size() {
            if next_frames == 0 {
                break;
            }
            let packet_frames = (next_frames as usize).min(LOOPBACK_SCRATCH_FRAMES);
            let byte_len = packet_frames * bytes_per_frame;
            let Ok((read_frames, _info)) =
                capture_client.read_from_device(&mut scratch_bytes[..byte_len])
            else {
                break;
            };
            let frames = read_frames as usize;
            if frames == 0 {
                continue;
            }

            bytes_to_stereo_frames(
                &scratch_bytes[..frames * bytes_per_frame],
                2,
                &mut scratch_frames[..frames],
            );

            let writable = audio_tx.slots().min(frames);
            if writable > 0
                && let Ok(mut chunk) = audio_tx.write_chunk(writable)
            {
                let (a, b) = chunk.as_mut_slices();
                let a_len = a.len();
                a.copy_from_slice(&scratch_frames[..a_len]);
                if !b.is_empty() {
                    b.copy_from_slice(&scratch_frames[a_len..writable]);
                }
                chunk.commit_all();
            }
        }
    }

    let _ = audio_client.stop_stream();
    alive_flag.store(false, Ordering::Release);
}

fn app_aggregator_loop(
    buffer_mode: BufferMode,
    stop_flag: Arc<AtomicBool>,
    has_targets: Arc<AtomicBool>,
    params: Arc<MixerParams>,
    mut add_rx: rtrb::Consumer<ActiveWorkerConsumer>,
    mut drop_tx: rtrb::Producer<ActiveWorkerConsumer>,
    mut app_tx: rtrb::Producer<StereoFrame>,
) {
    let mut mmcss_guard: Option<MmcssGuard> = None;

    let tick_ms = buffer_mode.mixer_tick_ms();
    let block_frames = ((TARGET_SAMPLE_RATE as usize * tick_ms as usize) / 1000).max(128);

    let mut workers: Vec<ActiveWorkerConsumer> = Vec::with_capacity(32);
    let mut worker_buf = vec![StereoFrame::default(); block_frames];
    let mut sum_buf = vec![StereoFrame::default(); block_frames];
    let timer = HighResPeriodicTimer::new(tick_ms);
    let mut start_instant = Instant::now();
    let mut produced_frames = 0u64;
    let mut was_active = false;

    while !stop_flag.load(Ordering::Acquire) {
        while let Ok(w) = add_rx.pop() {
            if workers.len() < 32 {
                workers.push(w);
            } else {
                let _ = drop_tx.push(w);
            }
        }
        let mut idx = 0usize;
        while idx < workers.len() {
            let dead = !workers[idx].alive_flag.load(Ordering::Acquire)
                || workers[idx].remove_flag.load(Ordering::Acquire);
            if dead && drop_tx.slots() > 0 {
                let removed = workers.swap_remove(idx);
                let _ = drop_tx.push(removed);
            } else {
                idx += 1;
            }
        }

        let has_any = has_targets.load(Ordering::Acquire);
        let active_now =
            has_any && !workers.is_empty() && !params.app_muted.load(Ordering::Relaxed);

        if !active_now {
            for w in &mut workers {
                w.resampler.reset();
                let n = w.consumer.slots();
                if n > 0
                    && let Ok(c) = w.consumer.read_chunk(n)
                {
                    c.commit_all();
                }
            }
            if was_active {
                mmcss_guard = None;
                was_active = false;
            }
            let sleep_ms = if !has_any && workers.is_empty() { 100 } else { 20 };
            thread::sleep(Duration::from_millis(sleep_ms));
            continue;
        }

        if !was_active {
            mmcss_guard = MmcssGuard::enter_pro_audio().ok();
            was_active = true;
            start_instant = Instant::now();
            produced_frames = 0;
        }
        let _ = &mmcss_guard;

        if let Some(ref t) = timer {
            t.wait(50);
        } else {
            thread::sleep(Duration::from_millis(tick_ms as u64));
        }
        if stop_flag.load(Ordering::Acquire) {
            break;
        }

        let elapsed = start_instant.elapsed().as_secs_f64();
        let expected = (elapsed * TARGET_SAMPLE_RATE as f64) as u64;
        let mut due = expected.saturating_sub(produced_frames) as usize;
        if due > block_frames * 4 {
            produced_frames = expected.saturating_sub(block_frames as u64);
            due = block_frames;
        }

        while due >= 64 {
            let chunk = due.min(block_frames);
            sum_buf[..chunk].fill(StereoFrame::default());

            for w in &mut workers {
                let _ = w.resampler.pull_frames(&mut w.consumer, &mut worker_buf[..chunk]);
                for (dst, &src) in sum_buf[..chunk].iter_mut().zip(&worker_buf[..chunk]) {
                    dst.l += src.l;
                    dst.r += src.r;
                }
            }

            let writable = app_tx.slots().min(chunk);
            if writable > 0
                && let Ok(mut out) = app_tx.write_chunk(writable)
            {
                let (a, b) = out.as_mut_slices();
                let a_len = a.len();
                a.copy_from_slice(&sum_buf[..a_len]);
                if !b.is_empty() {
                    b.copy_from_slice(&sum_buf[a_len..writable]);
                }
                out.commit_all();
            }

            produced_frames += chunk as u64;
            due -= chunk;
        }
    }

    for w in workers.drain(..) {
        let _ = drop_tx.push(w);
    }
}
