use eframe::egui;
use rizuka_engine::{BufferMode, NoiseCancelMode};

use crate::config::{
    AppConfig, BufferModeSetting, Language, MicHotkeyMode, NoiseCancelSetting, ThemePreference,
    app_data_dir,
};
use crate::shared::{DeviceInventory, capture_egui_hotkey, open_folder_in_explorer};
use crate::theme::{Palette, draw_divider, flat_action_button, flat_link};

#[derive(Copy, Clone, Eq, PartialEq)]
pub enum CaptureTarget {
    None,
    StopAll,
    MicHold,
}

pub struct SettingsState {
    pub capturing: CaptureTarget,
    pub preview_busy: bool,
    pub preview_status: String,
    pub windows_startup: bool,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            capturing: CaptureTarget::None,
            preview_busy: false,
            preview_status: String::new(),
            windows_startup: false,
        }
    }
}

pub enum SettingsOutput {
    None,
    Back,
    DevicesOrBufferChanged,
    NoiseCancelChanged,
    HotkeysChanged,
    RefreshDevices,
    ThemeChanged,
    LanguageChanged,
    StartupToggled(bool),
    RestartWizard,
    TestOut2Preview,
    ConfigChanged,
}

pub fn render_settings(
    ui: &mut egui::Ui,
    content_w: f32,
    pal: Palette,
    state: &mut SettingsState,
    cfg: &mut AppConfig,
    inv: &DeviceInventory,
) -> SettingsOutput {
    let mut out = SettingsOutput::None;
    let l = cfg.language;

    if state.capturing != CaptureTarget::None
        && let Some(captured) = capture_egui_hotkey(ui.ctx())
    {
        if let Some(new_hk) = captured {
            match state.capturing {
                CaptureTarget::StopAll => cfg.stop_all_hotkey = new_hk,
                CaptureTarget::MicHold => cfg.mic_hotkey = new_hk,
                CaptureTarget::None => {}
            }
            out = SettingsOutput::HotkeysChanged;
        }
        state.capturing = CaptureTarget::None;
    }

    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(l.t("Rizuka — Settings", "Rizuka — Pengaturan"))
                .size(15.5)
                .strong()
                .color(pal.ink),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if flat_link(ui, l.t("Back", "Kembali"), pal.mut_, pal.ink, false).clicked() {
                state.capturing = CaptureTarget::None;
                out = SettingsOutput::Back;
            }
        });
    });

    ui.add_space(12.0);
    draw_divider(ui, content_w, pal);
    ui.add_space(16.0);

    // 1. Audio Devices
    section_title(ui, l.t("Audio Devices", "Perangkat Audio"), pal);
    draw_divider(ui, content_w, pal);
    ui.add_space(10.0);

    let mic_label = inv
        .mics
        .iter()
        .find(|d| Some(d.id.as_str()) == cfg.mic_device_id.as_deref())
        .or_else(|| inv.mics.first())
        .map(|d| d.name.as_str())
        .unwrap_or_else(|| l.t("No microphone detected", "Tidak ada mikrofon"));

    setting_row(ui, content_w, "Mic (IN 1)", |ui| {
        egui::ComboBox::from_id_salt("set_mic_combo")
            .selected_text(mic_label)
            .width(300.0)
            .show_ui(ui, |ui| {
                for m in &inv.mics {
                    let sel = cfg.mic_device_id.as_deref() == Some(m.id.as_str());
                    if ui.selectable_label(sel, &m.name).clicked() {
                        cfg.mic_device_id = Some(m.id.clone());
                        out = SettingsOutput::DevicesOrBufferChanged;
                    }
                }
            });
    });

    let mon_label = inv
        .physical_outputs()
        .into_iter()
        .find(|d| Some(d.id.as_str()) == cfg.monitor_device_id.as_deref())
        .or_else(|| inv.outs.first())
        .map(|d| d.name.as_str())
        .unwrap_or_else(|| l.t("No headset detected", "Tidak ada headset"));

    setting_row(ui, content_w, "Monitor (OUT 1)", |ui| {
        egui::ComboBox::from_id_salt("set_mon_combo")
            .selected_text(mon_label)
            .width(300.0)
            .show_ui(ui, |ui| {
                for d in inv.physical_outputs() {
                    let sel = cfg.monitor_device_id.as_deref() == Some(d.id.as_str());
                    if ui.selectable_label(sel, &d.name).clicked() {
                        cfg.monitor_device_id = Some(d.id.clone());
                        out = SettingsOutput::DevicesOrBufferChanged;
                    }
                }
            });
    });

    let sim_label = l.t(
        "Simulation (VB-Cable not installed)",
        "Simulasi (VB-Cable belum dipasang)",
    );
    let virt_label = inv
        .outs
        .iter()
        .find(|d| Some(d.id.as_str()) == cfg.virtual_device_id.as_deref())
        .or_else(|| inv.virtual_cables().into_iter().next())
        .map(|d| d.name.as_str())
        .unwrap_or(sim_label);

    setting_row(
        ui,
        content_w,
        l.t("Virtual mic (OUT 2)", "Mic virtual (OUT 2)"),
        |ui| {
            egui::ComboBox::from_id_salt("set_virt_combo")
                .selected_text(virt_label)
                .width(300.0)
                .show_ui(ui, |ui| {
                    let mut is_none = cfg.virtual_device_id.is_none() && !inv.has_virtual_cable();
                    if ui.selectable_label(is_none, sim_label).clicked() {
                        cfg.virtual_device_id = None;
                        is_none = true;
                        out = SettingsOutput::DevicesOrBufferChanged;
                    }
                    let _ = is_none;
                    for d in &inv.outs {
                        if !d.is_virtual_cable {
                            continue;
                        }
                        let sel = cfg.virtual_device_id.as_deref() == Some(d.id.as_str());
                        if ui.selectable_label(sel, &d.name).clicked() {
                            cfg.virtual_device_id = Some(d.id.clone());
                            out = SettingsOutput::DevicesOrBufferChanged;
                        }
                    }
                });
        },
    );

    ui.horizontal(|ui| {
        if flat_action_button(
            ui,
            l.t("Refresh devices", "Muat ulang perangkat"),
            150.0,
            false,
            false,
            pal,
        )
        .clicked()
        {
            out = SettingsOutput::RefreshDevices;
        }
        ui.add_space(10.0);
        let test_txt = if state.preview_busy {
            l.t("Recording 4s...", "Sedang rekam 4d...")
        } else {
            l.t("Test 4s OUT 2 record", "Tes rekam 4 detik OUT 2")
        };
        if !state.preview_busy
            && flat_action_button(ui, test_txt, 175.0, false, false, pal).clicked()
        {
            out = SettingsOutput::TestOut2Preview;
        } else if state.preview_busy {
            ui.label(egui::RichText::new(test_txt).size(13.0).color(pal.acc));
        }
    });

    if !state.preview_status.is_empty() {
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(&state.preview_status)
                .size(12.5)
                .color(pal.mut_),
        );
    }

    if !inv.has_virtual_cable() {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(l.t("VB-Cable not installed:", "VB-Cable belum terpasang:"))
                    .size(12.5)
                    .color(pal.mut_),
            );
            if flat_link(
                ui,
                l.t(
                    "Download VB-Audio Cable (official)",
                    "Download VB-Audio Cable (resmi)",
                ),
                pal.acc,
                pal.ink,
                true,
            )
            .clicked()
            {
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab("https://vb-audio.com/Cable/"));
            }
        });
    }

    ui.add_space(22.0);

    // 2. Noise Cancelling & Buffer Mode
    section_title(
        ui,
        l.t(
            "Noise Cancelling & Latency",
            "Peredam Bising & Mode Buffer",
        ),
        pal,
    );
    draw_divider(ui, content_w, pal);
    ui.add_space(10.0);

    setting_row(
        ui,
        content_w,
        l.t("Noise Cancelling", "Peredam Bising"),
        |ui| {
            for mode in NoiseCancelMode::ALL {
                let setting = NoiseCancelSetting::from(mode);
                if ui
                    .selectable_label(cfg.noise_cancel_mode == setting, l.noise_cancel_name(mode))
                    .clicked()
                    && cfg.noise_cancel_mode != setting
                {
                    cfg.noise_cancel_mode = setting;
                    out = SettingsOutput::NoiseCancelChanged;
                }
            }
        },
    );
    let nc_hint = match NoiseCancelMode::from(cfg.noise_cancel_mode) {
        NoiseCancelMode::None => l.t(
            "Off: 0% DSP CPU, 0 ms extra delay (raw microphone).",
            "Mati: 0% CPU DSP, 0 ms jeda tambahan (suara mic mentah).",
        ),
        NoiseCancelMode::Low => l.t(
            "Low: gently cuts hum & hiss while keeping the most natural voice tone.",
            "Rendah: meredam desis pelan dengan warna suara paling alami.",
        ),
        NoiseCancelMode::Mid => l.t(
            "Mid (recommended): balanced voice clarity & room/fan suppression.",
            "Sedang (disarankan): seimbang antara kejernihan suara & peredam kipas.",
        ),
        NoiseCancelMode::High => l.t(
            "High: maximum suppression for loud fans, AC, and mechanical keyboards.",
            "Tinggi: peredaman maksimal untuk kipas kencang, AC, dan keyboard mekanik.",
        ),
    };
    ui.label(egui::RichText::new(nc_hint).size(12.0).color(pal.mut_));
    ui.add_space(10.0);

    for mode in BufferMode::ALL {
        let setting = BufferModeSetting::from(mode);
        let mut active = cfg.buffer_mode == setting;
        let desc = match mode {
            BufferMode::LowLatency => l.t(
                "Low Latency (shortest delay, for fast PCs)",
                "Low Latency (jeda tersingkat, untuk PC cepat)",
            ),
            BufferMode::Balanced => l.t(
                "Balanced (default, recommended < 30 ms)",
                "Balanced (standar, disarankan < 30 ms)",
            ),
            BufferMode::PotatoSafe => l.t(
                "Safe for Low-End PC (most crackle-resistant)",
                "Aman untuk PC Kentang (paling tahan kresek)",
            ),
        };
        if ui.radio_value(&mut active, true, desc).clicked() && cfg.buffer_mode != setting {
            cfg.buffer_mode = setting;
            out = SettingsOutput::DevicesOrBufferChanged;
        }
    }

    ui.add_space(22.0);

    // 3. Hotkeys & Mic Mode
    section_title(ui, l.t("Hotkeys & Mic Mode", "Tombol Pintas & Mic"), pal);
    draw_divider(ui, content_w, pal);
    ui.add_space(10.0);

    setting_row(
        ui,
        content_w,
        l.t("Stop All Hotkey", "Hotkey Stop Semua"),
        |ui| {
            let btn_lbl = if state.capturing == CaptureTarget::StopAll {
                l.t("Press a key...", "Tekan tombol...").to_string()
            } else if cfg.stop_all_hotkey.is_empty() {
                l.t("Not set", "Tidak disetel").to_string()
            } else {
                cfg.stop_all_hotkey.clone()
            };
            if flat_action_button(ui, &btn_lbl, 130.0, false, false, pal).clicked() {
                state.capturing = if state.capturing == CaptureTarget::StopAll {
                    CaptureTarget::None
                } else {
                    CaptureTarget::StopAll
                };
            }
            if !cfg.stop_all_hotkey.is_empty()
                && flat_link(ui, l.t("Clear", "Hapus"), pal.mut_, pal.bad, false).clicked()
            {
                cfg.stop_all_hotkey.clear();
                out = SettingsOutput::HotkeysChanged;
            }
        },
    );

    setting_row(ui, content_w, l.t("Mic Key Mode", "Mode Tombol Mic"), |ui| {
        egui::ComboBox::from_id_salt("set_mic_mode_combo")
            .selected_text(l.mic_mode_name(cfg.mic_hotkey_mode))
            .width(260.0)
            .show_ui(ui, |ui| {
                for m in MicHotkeyMode::ALL {
                    if ui
                        .selectable_label(cfg.mic_hotkey_mode == m, l.mic_mode_name(m))
                        .clicked()
                    {
                        cfg.mic_hotkey_mode = m;
                        out = SettingsOutput::HotkeysChanged;
                    }
                }
            });
    });

    if cfg.mic_hotkey_mode != MicHotkeyMode::Normal {
        setting_row(ui, content_w, "PTT / PTM Hotkey", |ui| {
            let btn_lbl = if state.capturing == CaptureTarget::MicHold {
                l.t("Press a key...", "Tekan tombol...").to_string()
            } else if cfg.mic_hotkey.is_empty() {
                l.t("Click to set", "Klik untuk atur").to_string()
            } else {
                cfg.mic_hotkey.clone()
            };
            if flat_action_button(ui, &btn_lbl, 130.0, false, false, pal).clicked() {
                state.capturing = if state.capturing == CaptureTarget::MicHold {
                    CaptureTarget::None
                } else {
                    CaptureTarget::MicHold
                };
            }
            ui.label(
                egui::RichText::new(l.t(
                    "Anti-cheat safe (RegisterHotKey)",
                    "Aman dari anti-cheat (RegisterHotKey)",
                ))
                .size(12.0)
                .color(pal.mut_),
            );
        });
    }

    ui.add_space(22.0);

    // 4. General & Appearance
    section_title(ui, l.t("General & Appearance", "Umum & Tampilan"), pal);
    draw_divider(ui, content_w, pal);
    ui.add_space(10.0);

    setting_row(ui, content_w, l.t("Language", "Bahasa"), |ui| {
        for lang_opt in Language::ALL {
            if ui
                .selectable_label(cfg.language == lang_opt, lang_opt.label())
                .clicked()
                && cfg.language != lang_opt
            {
                cfg.language = lang_opt;
                out = SettingsOutput::LanguageChanged;
            }
        }
    });

    setting_row(ui, content_w, l.t("Theme", "Tema"), |ui| {
        for pref in [
            ThemePreference::System,
            ThemePreference::Light,
            ThemePreference::Dark,
        ] {
            if ui
                .selectable_label(cfg.theme == pref, l.theme_name(pref))
                .clicked()
            {
                cfg.theme = pref;
                out = SettingsOutput::ThemeChanged;
            }
        }
    });

    let mut startup = state.windows_startup;
    if ui
        .checkbox(
            &mut startup,
            l.t("Launch when Windows starts", "Jalankan saat Windows menyala"),
        )
        .changed()
    {
        state.windows_startup = startup;
        out = SettingsOutput::StartupToggled(startup);
    }

    if ui
        .checkbox(
            &mut cfg.start_minimized,
            l.t(
                "Start hidden in System Tray",
                "Mulai langsung tersembunyi di System Tray",
            ),
        )
        .changed()
    {
        out = SettingsOutput::ConfigChanged;
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if flat_action_button(
            ui,
            l.t("Run Setup Wizard", "Jalankan Wizard Awal"),
            156.0,
            false,
            false,
            pal,
        )
        .clicked()
        {
            out = SettingsOutput::RestartWizard;
        }
        ui.add_space(8.0);
        if flat_action_button(
            ui,
            l.t("Open Log Folder", "Buka Folder Log"),
            136.0,
            false,
            false,
            pal,
        )
        .clicked()
        {
            let dir = app_data_dir();
            let _ = std::fs::create_dir_all(&dir);
            open_folder_in_explorer(&dir);
        }
    });

    ui.add_space(22.0);

    // 5. About
    section_title(ui, l.t("About", "Tentang"), pal);
    draw_divider(ui, content_w, pal);
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new(format!(
            "Rizuka v{} — {}",
            env!("CARGO_PKG_VERSION"),
            l.t(
                "100% Free & Open-Source (MIT License)",
                "100% Gratis & Open-Source (Lisensi MIT)",
            )
        ))
        .size(13.5)
        .color(pal.ink),
    );
    ui.label(
        egui::RichText::new(l.t("Created by Rizu / Yuuka", "Dibuat oleh Rizu / Yuuka"))
            .size(13.5)
            .color(pal.mut_),
    );
    ui.add_space(4.0);
    if flat_link(
        ui,
        "GitHub: github.com/YuEx-DEV/rizuka",
        pal.acc,
        pal.ink,
        true,
    )
    .clicked()
    {
        ui.ctx()
            .open_url(egui::OpenUrl::new_tab("https://github.com/YuEx-DEV/rizuka"));
    }

    out
}

fn section_title(ui: &mut egui::Ui, title: &str, pal: Palette) {
    ui.label(egui::RichText::new(title).size(13.0).color(pal.mut_));
    ui.add_space(4.0);
}

fn setting_row(
    ui: &mut egui::Ui,
    content_w: f32,
    label: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let narrow = content_w < 460.0;
    if narrow {
        ui.label(label);
        ui.horizontal(add_contents);
    } else {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::Vec2::new(150.0, 26.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(label);
                },
            );
            add_contents(ui);
        });
    }
    ui.add_space(8.0);
}
