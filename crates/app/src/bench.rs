use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use rizuka_engine::{
    BufferMode, EngineConfig, NoiseCancelMode, RizukaEngine, VoicePreset, list_capture_devices,
    list_render_devices,
    perf_bench::{measure_balanced_pipeline_latency_ms, run_accelerated_soak},
};
use rizuka_soundboard::SoundPlayMode;

use crate::shared::{pick_recommended_headphone, pick_recommended_mic, resolve_sounds_dir};

pub fn run_bench() {
    println!("=== Rizuka Fase 7 — Uji Performa, Latensi & Ketahanan 8 Jam ===");

    let raw_delay_ms = measure_balanced_pipeline_latency_ms(false);
    let clean_delay_ms = measure_balanced_pipeline_latency_ms(true);
    println!(
        "[1] Latensi Mic -> Mic Virtual (Mode Balanced): mentah={raw_delay_ms:.2} ms, +Pembersih Suara={clean_delay_ms:.2} ms (target < 30 ms)"
    );

    println!("[2] Uji stabilitas live perangkat keras 15 detik (Mic + Cleaner + Gua + Soundboard Loop)...");
    run_live_hardware_soak(Duration::from_secs(15));

    let soak_secs = std::env::var("RIZUKA_SOAK_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(28_800);
    println!("[3] Menjalankan simulasi nonstop {soak_secs} detik (@ 48 kHz + clock drift +/-120 ppm + seluruh 8 preset + RNNoise + Soundboard)...");
    let sounds_dir = resolve_sounds_dir();
    let bruh_wav = sounds_dir.join("bruh.wav");
    let report = run_accelerated_soak(soak_secs, bruh_wav.exists().then_some(bruh_wav.as_path()));
    println!(
        "    Selesai simulasi {soak_secs}s ({} frame) dalam {:.2}s ({:.1}x real-time): underrun={}, overrun={}, non_finite={}",
        report.total_frames,
        report.elapsed_secs,
        report.speed_factor,
        report.underruns,
        report.overruns,
        report.non_finite,
    );
}

fn run_live_hardware_soak(duration: Duration) {
    let mics = list_capture_devices().unwrap_or_default();
    let outs = list_render_devices().unwrap_or_default();
    let mic = (!mics.is_empty()).then(|| &mics[pick_recommended_mic(&mics)]);
    let mon = (!outs.is_empty()).then(|| &outs[pick_recommended_headphone(&outs)]);
    let virt = outs.iter().find(|d| d.is_virtual_cable);

    let cfg = EngineConfig {
        mic_device_id: mic.map(|m| m.id.clone()),
        monitor_device_id: mon.map(|m| m.id.clone()),
        monitor_label: mon
            .map(|m| m.name.clone())
            .unwrap_or_else(|| "Monitor".to_string()),
        virtual_device_id: virt.map(|v| v.id.clone()),
        virtual_label: virt
            .map(|v| v.name.clone())
            .unwrap_or_else(|| "Simulasi OUT 2".to_string()),
        buffer_mode: BufferMode::Balanced,
        selected_app_exes: Vec::new(),
    };

    let mut engine = match RizukaEngine::start(cfg) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Gagal mulai engine untuk live soak: {e}");
            return;
        }
    };

    engine.params().set_noise_cancel_mode(NoiseCancelMode::Mid);
    engine.params().set_voice_preset(VoicePreset::Gua);
    engine.params().hear_me.store(false, Ordering::Relaxed);
    engine.params().hear_soundboard.store(true, Ordering::Relaxed);

    let sounds_dir = resolve_sounds_dir();
    let _ = engine.load_sound_file(0, &sounds_dir.join("bruh.wav"), 0.4, SoundPlayMode::Loop);
    engine.trigger_sound_pad(0);

    thread::sleep(Duration::from_secs(1));
    let tel0 = engine.telemetry();
    let u0 = tel0.underrun_count.load(Ordering::Relaxed);
    let o0 = tel0.overrun_count.load(Ordering::Relaxed);

    thread::sleep(duration);

    let tel1 = engine.telemetry();
    let u1 = tel1.underrun_count.load(Ordering::Relaxed);
    let o1 = tel1.overrun_count.load(Ordering::Relaxed);
    println!(
        "    Live soak {}s selesai: delta_underrun={}, delta_overrun={}, ticks={}",
        duration.as_secs(),
        u1.saturating_sub(u0),
        o1.saturating_sub(o0),
        tel1.ticks_processed.load(Ordering::Relaxed),
    );
    engine.stop();
}
