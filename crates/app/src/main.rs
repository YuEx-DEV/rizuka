#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bench;
mod config;
mod hotkey;
mod icon;
mod modals;
mod settings;
mod shared;
mod theme;
mod tray;
mod ui_app;
mod wizard;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use eframe::egui;
use global_hotkey::HotKeyState;
use rizuka_engine::{
    BufferMode, EngineConfig, NoiseCancelMode, RizukaEngine, VoicePreset,
    is_process_loopback_supported, list_audio_applications, list_capture_devices,
    list_render_devices, windows_build_number,
};
use rizuka_soundboard::ensure_builtin_wav_assets;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
};

use crate::config::{AppConfig, MicHotkeyMode, default_builtin_pads};
use crate::hotkey::{GlobalHotkeyService, HotkeyAction};
use crate::icon::build_egui_icon;
use crate::shared::{
    build_hotkey_bindings, pick_recommended_headphone, pick_recommended_mic, resolve_sounds_dir,
    sync_pads_into_engine,
};
use crate::ui_app::RizukaApp;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--list") {
        attach_console_if_unredirected();
        run_list();
        return;
    }
    if args.iter().any(|a| a == "--smoke-test") {
        attach_console_if_unredirected();
        run_smoke_test();
        return;
    }
    if args.iter().any(|a| a == "--bench") {
        attach_console_if_unredirected();
        bench::run_bench();
        return;
    }

    let cfg = AppConfig::load_or_default();
    let start_minimized = args.iter().any(|a| a == "--minimized") || cfg.start_minimized;

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Rizuka")
        .with_inner_size([900.0, 560.0])
        .with_min_inner_size([380.0, 460.0])
        .with_icon(Arc::new(build_egui_icon()));
    if start_minimized {
        viewport = viewport.with_visible(false);
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        persist_window: true,
        system_font_fallback: false,
        glow_options: eframe::egui_glow::GlowConfiguration {
            // Windows DWM sudah melakukan VSync komposisi; SwapInterval=0 menghindari stall
            // WGL-on-D3D12 (130-650 ms) pada Intel UHD saat jendela direstore dari minimize.
            vsync: false,
            ..Default::default()
        },
        ..Default::default()
    };

    if let Err(e) = eframe::run_native(
        "Rizuka",
        options,
        Box::new(move |cc| Ok(Box::new(RizukaApp::new(cc, start_minimized)))),
    ) {
        eprintln!("Gagal membuka jendela Rizuka: {e}");
    }
}

fn attach_console_if_unredirected() {
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE).unwrap_or(HANDLE(std::ptr::null_mut()));
        if out.is_invalid() || out.0.is_null() {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn run_list() {
    println!("=== Daftar Perangkat & Aplikasi Audio Rizuka ===");
    println!(
        "Windows Build: {} (Process Loopback IN 2: {})",
        windows_build_number(),
        if is_process_loopback_supported() {
            "Didukung"
        } else {
            "Tidak didukung"
        }
    );

    match list_capture_devices() {
        Ok(mics) => {
            println!("Input (Mic):");
            for (i, d) in mics.iter().enumerate() {
                println!(
                    "  [{}] {}{}",
                    i + 1,
                    d.name,
                    if d.is_default { " (Utama)" } else { "" }
                );
            }
        }
        Err(e) => eprintln!("Gagal membaca daftar mic: {e}"),
    }

    match list_render_devices() {
        Ok(outs) => {
            println!("Output (Headset/Speaker/Virtual):");
            for (i, d) in outs.iter().enumerate() {
                let tag = if d.is_virtual_cable {
                    " [VB-Cable]"
                } else if d.is_default {
                    " (Utama)"
                } else {
                    ""
                };
                println!("  [{}] {}{}", i + 1, d.name, tag);
            }
        }
        Err(e) => eprintln!("Gagal membaca daftar output: {e}"),
    }

    match list_audio_applications() {
        Ok(apps) => {
            println!("Aplikasi Audio (IN 2):");
            if apps.is_empty() {
                println!("  (Belum ada aplikasi yang sedang memutar suara)");
            } else {
                for (i, a) in apps.iter().enumerate() {
                    let st = if a.is_playing { "bunyi" } else { "diam" };
                    let warn = if a.is_chat_app { " [APP CHAT]" } else { "" };
                    println!(
                        "  [{}] {} ({}) [{}]{}",
                        i + 1,
                        a.display_name,
                        a.exe_name,
                        st,
                        warn
                    );
                }
            }
        }
        Err(e) => eprintln!("Gagal membaca daftar aplikasi: {e}"),
    }
}

fn run_smoke_test() {
    let sounds_dir = resolve_sounds_dir();
    let _ = ensure_builtin_wav_assets(&sounds_dir);

    let mics = list_capture_devices().unwrap_or_default();
    let outs = list_render_devices().unwrap_or_default();
    let mic = (!mics.is_empty()).then(|| &mics[pick_recommended_mic(&mics)]);
    let mon = (!outs.is_empty()).then(|| &outs[pick_recommended_headphone(&outs)]);
    let virt = outs.iter().find(|d| d.is_virtual_cable);

    println!(
        "Smoke test Fase 6: sounds_dir={}, mic={:?}, mon={:?}, virt={:?}",
        sounds_dir.display(),
        mic.map(|m| m.name.as_str()),
        mon.map(|m| m.name.as_str()),
        virt.map(|v| v.name.as_str()),
    );

    let pads = default_builtin_pads();
    let config = EngineConfig {
        mic_device_id: mic.map(|m| m.id.clone()),
        monitor_device_id: mon.map(|m| m.id.clone()),
        monitor_label: mon
            .map(|m| m.name.clone())
            .unwrap_or_else(|| "Monitor Standar".to_string()),
        virtual_device_id: virt.map(|v| v.id.clone()),
        virtual_label: virt
            .map(|v| v.name.clone())
            .unwrap_or_else(|| "Simulasi OUT 2 (VB-Cable belum dipasang)".to_string()),
        buffer_mode: BufferMode::Balanced,
        selected_app_exes: Vec::new(),
    };

    match RizukaEngine::start(config) {
        Ok(mut engine) => {
            sync_pads_into_engine(&engine, &pads, &sounds_dir);
            println!("Soundboard pads dimuat: {}", pads.len());

            engine.params().set_noise_cancel_mode(NoiseCancelMode::Mid);
            for preset in VoicePreset::ALL {
                engine.params().set_voice_preset(preset);
                thread::sleep(Duration::from_millis(30));
            }
            engine.params().set_voice_preset(VoicePreset::Normal);

            let bindings = build_hotkey_bindings(&pads, "F7", MicHotkeyMode::PushToTalk, "F8");
            let trig = engine.soundboard_trigger();
            match GlobalHotkeyService::start(bindings, move |action, state| {
                if state == HotKeyState::Pressed {
                    match action {
                        HotkeyAction::TriggerPad(id) => trig.trigger_pad(id),
                        HotkeyAction::StopAllSounds => trig.stop_all(),
                        HotkeyAction::MicHoldKey => {}
                    }
                }
            }) {
                Ok((mut svc, warns)) => {
                    println!("GlobalHotKey aktif (peringatan={}): {:?}", warns.len(), warns);
                    engine.trigger_sound_pad(1);
                    thread::sleep(Duration::from_millis(120));
                    let tel = engine.telemetry();
                    println!(
                        "Saat pad berbunyi: playing={}, out1_peak={:.4}, out2_peak={:.4}, underrun={}, overrun={}",
                        engine.any_sound_playing(),
                        tel.out1_mon_peak(),
                        tel.out2_virt_peak(),
                        tel.underrun_count.load(Ordering::Relaxed),
                        tel.overrun_count.load(Ordering::Relaxed),
                    );
                    engine.stop_all_sounds();
                    thread::sleep(Duration::from_millis(80));
                    println!("Setelah Stop Semua: playing={}", engine.any_sound_playing());
                    svc.stop();
                }
                Err(e) => {
                    eprintln!("Gagal memulai GlobalHotkeyService: {e}");
                    std::process::exit(1);
                }
            }

            engine.stop();
        }
        Err(e) => {
            eprintln!("Smoke test Fase 6 gagal: {e}");
            std::process::exit(1);
        }
    }
}
