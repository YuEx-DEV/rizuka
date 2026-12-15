use eframe::egui;
use rizuka_engine::is_chat_app_exe;

use crate::config::{AppConfig, Language};
use crate::shared::{DeviceInventory, pick_recommended_headphone, pick_recommended_mic};
use crate::theme::{Palette, draw_divider, flat_action_button, flat_link};

#[derive(Default)]
pub struct WizardState {
    pub step: u8,
}

pub enum WizardOutput {
    None,
    RefreshDevices,
    RefreshApps,
    DevicesChanged,
    AppsChanged,
    LanguageChanged,
    Finished,
}

pub fn render_wizard(
    ui: &mut egui::Ui,
    content_w: f32,
    pal: Palette,
    state: &mut WizardState,
    cfg: &mut AppConfig,
    inv: &DeviceInventory,
    scanning: bool,
) -> WizardOutput {
    let mut output = WizardOutput::None;
    let step_idx = state.step.clamp(1, 5);
    let l = cfg.language;

    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(l.t("Rizuka — First-Time Setup", "Rizuka — Pengaturan Awal"))
                .size(15.5)
                .strong()
                .color(pal.ink),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let step_txt = match l {
                Language::En => format!("Step {step_idx} of 5"),
                Language::Id => format!("Langkah {step_idx} dari 5"),
            };
            ui.label(egui::RichText::new(step_txt).size(13.0).color(pal.mut_));
            ui.add_space(12.0);
            let switch_lbl = match l {
                Language::En => "ID",
                Language::Id => "EN",
            };
            if flat_link(ui, switch_lbl, pal.acc, pal.ink, false).clicked() {
                cfg.language = match l {
                    Language::En => Language::Id,
                    Language::Id => Language::En,
                };
                output = WizardOutput::LanguageChanged;
            }
        });
    });
    ui.add_space(12.0);
    draw_divider(ui, content_w, pal);
    ui.add_space(18.0);

    match step_idx {
        1 => {
            ui.label(
                egui::RichText::new(l.t("1. Select Your Microphone (IN 1)", "1. Pilih Mikrofon Anda (IN 1)"))
                    .size(14.5)
                    .color(pal.ink),
            );
            ui.label(
                egui::RichText::new(l.t(
                    "Audio from this microphone will be processed and sent to Discord/games.",
                    "Suara dari mikrofon ini yang akan diproses dan dikirim ke Discord/game.",
                ))
                .size(13.0)
                .color(pal.mut_),
            );
            ui.add_space(12.0);
            if inv.mics.is_empty() {
                if scanning {
                    ui.label(
                        egui::RichText::new(l.t(
                            "Scanning microphones on your PC...",
                            "Sedang memindai mikrofon di komputer Anda...",
                        ))
                        .color(pal.mut_),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(l.t(
                            "No microphone detected yet. Make sure your mic is plugged in.",
                            "Belum ada mikrofon yang terdeteksi. Pastikan mic sudah dicolok.",
                        ))
                        .color(pal.bad),
                    );
                }
            } else {
                let rec = pick_recommended_mic(&inv.mics);
                if cfg.mic_device_id.is_none() {
                    cfg.mic_device_id = Some(inv.mics[rec].id.clone());
                }
                for (i, mic) in inv.mics.iter().enumerate() {
                    let selected = cfg.mic_device_id.as_deref() == Some(mic.id.as_str());
                    let tag = if i == rec {
                        l.t(" (Recommended)", " (Disarankan)")
                    } else if mic.is_default {
                        l.t(" (Default)", " (Utama)")
                    } else {
                        ""
                    };
                    let label = format!("{}{}", mic.name, tag);
                    if selectable_row(ui, content_w, &label, selected, pal).clicked() {
                        cfg.mic_device_id = Some(mic.id.clone());
                        output = WizardOutput::DevicesChanged;
                    }
                    ui.add_space(4.0);
                }
            }
            ui.add_space(8.0);
            if flat_link(
                ui,
                l.t("Refresh microphone list", "Muat ulang daftar mikrofon"),
                pal.acc,
                pal.ink,
                false,
            )
            .clicked()
            {
                output = WizardOutput::RefreshDevices;
            }
        }
        2 => {
            ui.label(
                egui::RichText::new(l.t(
                    "2. Select Headset / Speaker for Monitor (OUT 1)",
                    "2. Pilih Headset / Speaker untuk Monitor (OUT 1)",
                ))
                .size(14.5)
                .color(pal.ink),
            );
            ui.label(
                egui::RichText::new(l.t(
                    "Used to hear your soundboard and (if enabled) your own microphone.",
                    "Dipakai untuk mendengar soundboard dan (jika diaktifkan) suara mic Anda sendiri.",
                ))
                .size(13.0)
                .color(pal.mut_),
            );
            ui.add_space(12.0);
            let phys = inv.physical_outputs();
            if phys.is_empty() {
                if scanning {
                    ui.label(
                        egui::RichText::new(l.t(
                            "Scanning headsets / speakers...",
                            "Sedang memindai headset / speaker...",
                        ))
                        .color(pal.mut_),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(l.t(
                            "No physical headset/speaker detected yet.",
                            "Belum ada headset/speaker fisik yang terdeteksi.",
                        ))
                        .color(pal.bad),
                    );
                }
            } else {
                let rec_full = pick_recommended_headphone(&inv.outs);
                let rec_id = inv.outs.get(rec_full).map(|d| d.id.as_str());
                if cfg.monitor_device_id.is_none()
                    && let Some(id) = rec_id
                {
                    cfg.monitor_device_id = Some(id.to_string());
                }
                for out in phys {
                    let selected = cfg.monitor_device_id.as_deref() == Some(out.id.as_str());
                    let tag = if Some(out.id.as_str()) == rec_id {
                        l.t(" (Recommended)", " (Disarankan)")
                    } else if out.is_default {
                        l.t(" (Default)", " (Utama)")
                    } else {
                        ""
                    };
                    let label = format!("{}{}", out.name, tag);
                    if selectable_row(ui, content_w, &label, selected, pal).clicked() {
                        cfg.monitor_device_id = Some(out.id.clone());
                        output = WizardOutput::DevicesChanged;
                    }
                    ui.add_space(4.0);
                }
            }
            ui.add_space(8.0);
            if flat_link(
                ui,
                l.t("Refresh headset list", "Muat ulang daftar headset"),
                pal.acc,
                pal.ink,
                false,
            )
            .clicked()
            {
                output = WizardOutput::RefreshDevices;
            }
        }
        3 => {
            ui.label(
                egui::RichText::new(l.t(
                    "3. Check Virtual Mic — VB-Cable (OUT 2)",
                    "3. Cek Mic Virtual — VB-Cable (OUT 2)",
                ))
                .size(14.5)
                .color(pal.ink),
            );
            ui.add_space(8.0);
            let cables = inv.virtual_cables();
            if let Some(vc) = cables.first() {
                ui.label(
                    egui::RichText::new(format!(
                        "{}: {}",
                        l.t("Installed", "Sudah terpasang"),
                        vc.name
                    ))
                    .size(14.0)
                    .color(pal.acc),
                );
                ui.label(
                    egui::RichText::new(l.t(
                        "Rizuka is ready to send mixed mic + app + soundboard audio to Discord/OBS.",
                        "Rizuka siap mengirim suara gabungan mic + aplikasi + soundboard ke Discord/OBS.",
                    ))
                    .size(13.0)
                    .color(pal.mut_),
                );
                if cfg.virtual_device_id.is_none() {
                    cfg.virtual_device_id = Some(vc.id.clone());
                }
            } else {
                ui.label(
                    egui::RichText::new(l.t(
                        "VB-Audio Virtual Cable is not installed on Windows yet.",
                        "VB-Audio Virtual Cable belum terpasang di Windows Anda.",
                    ))
                    .size(14.0)
                    .color(pal.bad),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(l.t(
                        "You can install it later and click \"Next\" now to try audio in your headset first.",
                        "Jika ingin pasang nanti saja setelah mencoba suara di headset, Anda boleh langsung tekan \"Lanjut\".",
                    ))
                    .size(13.0)
                    .color(pal.mut_),
                );
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(l.t(
                        "How to install VB-Cable (free, official):",
                        "Cara pasang VB-Cable (gratis, resmi):",
                    ))
                    .size(13.5)
                    .color(pal.ink),
                );
                ui.label(
                    egui::RichText::new(l.t(
                        "1. Click the official link below, then click Download VBCABLE Driver.",
                        "1. Klik tautan resmi di bawah, lalu pilih tombol Download VBCABLE Driver.",
                    ))
                    .size(13.0)
                    .color(pal.mut_),
                );
                ui.label(
                    egui::RichText::new(l.t(
                        "2. Extract the downloaded .zip file, right-click VBCABLE_Setup_x64.exe -> Run as administrator.",
                        "2. Ekstrak file .zip yang terunduh, klik kanan VBCABLE_Setup_x64.exe -> Run as administrator.",
                    ))
                    .size(13.0)
                    .color(pal.mut_),
                );
                ui.label(
                    egui::RichText::new(l.t(
                        "3. Click Install Driver, then click \"Check Again\" below.",
                        "3. Klik Install Driver, lalu klik tombol \"Cek Ulang\" di bawah ini.",
                    ))
                    .size(13.0)
                    .color(pal.mut_),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if flat_link(
                        ui,
                        l.t(
                            "Open official VB-Audio Cable website",
                            "Buka situs resmi VB-Audio Cable",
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
                    ui.add_space(16.0);
                    if flat_action_button(
                        ui,
                        l.t("Check Again", "Cek Ulang"),
                        96.0,
                        false,
                        false,
                        pal,
                    )
                    .clicked()
                    {
                        output = WizardOutput::RefreshDevices;
                    }
                });
            }
        }
        4 => {
            ui.label(
                egui::RichText::new(l.t(
                    "4. Pick Apps to Send to Virtual Mic (Optional)",
                    "4. Pilih Aplikasi untuk Dikirim ke Mic Virtual (Opsional)",
                ))
                .size(14.5)
                .color(pal.ink),
            );
            ui.label(
                egui::RichText::new(l.t(
                    "For example Spotify or your browser. You can skip this and set it anytime from the main screen.",
                    "Misalnya Spotify atau browser. Boleh dikosongkan dan diatur nanti dari layar utama.",
                ))
                .size(13.0)
                .color(pal.mut_),
            );
            ui.add_space(10.0);
            if !inv.loopback_supported {
                ui.label(
                    egui::RichText::new(l.t(
                        "Your Windows version is below 2004, so per-app audio capture is disabled.",
                        "Windows Anda di bawah versi 2004, fitur tangkap suara per-aplikasi tidak aktif.",
                    ))
                    .size(13.0)
                    .color(pal.bad),
                );
            } else {
                if flat_link(
                    ui,
                    l.t("Refresh active apps list", "Muat ulang daftar aplikasi yang bunyi"),
                    pal.acc,
                    pal.ink,
                    false,
                )
                .clicked()
                {
                    output = WizardOutput::RefreshApps;
                }
                ui.add_space(6.0);
                if inv.apps.is_empty() && cfg.selected_app_exes.is_empty() {
                    ui.label(
                        egui::RichText::new(l.t(
                            "No other apps are currently playing audio.",
                            "Belum ada aplikasi lain yang sedang mengeluarkan suara.",
                        ))
                        .size(13.0)
                        .color(pal.mut_),
                    );
                } else {
                    let mut has_chat = false;
                    for app in &inv.apps {
                        let mut checked = cfg
                            .selected_app_exes
                            .iter()
                            .any(|e| e.eq_ignore_ascii_case(&app.exe_name));
                        let tag = if app.is_playing {
                            l.t(" (playing)", " (sedang bunyi)")
                        } else {
                            ""
                        };
                        let label = format!("{}{}", app.display_name, tag);
                        if ui.checkbox(&mut checked, label).changed() {
                            if checked {
                                if !cfg
                                    .selected_app_exes
                                    .iter()
                                    .any(|e| e.eq_ignore_ascii_case(&app.exe_name))
                                {
                                    cfg.selected_app_exes.push(app.exe_name.clone());
                                }
                            } else {
                                cfg.selected_app_exes
                                    .retain(|e| !e.eq_ignore_ascii_case(&app.exe_name));
                            }
                            output = WizardOutput::AppsChanged;
                        }
                        if checked && (app.is_chat_app || is_chat_app_exe(&app.exe_name)) {
                            has_chat = true;
                        }
                    }
                    if has_chat {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "{}: {}",
                                l.t("Warning", "Peringatan"),
                                l.chat_echo_warning()
                            ))
                            .size(13.0)
                            .color(pal.bad),
                        );
                    }
                }
            }
        }
        _ => {
            ui.label(
                egui::RichText::new(l.t(
                    "5. How to Use with Discord / OBS / Zoom",
                    "5. Cara Memakai di Discord / OBS / Zoom",
                ))
                .size(14.5)
                .color(pal.ink),
            );
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(l.t(
                    "1. Open Discord -> User Settings (gear icon) -> Voice & Video.",
                    "1. Buka Discord -> Pengaturan (ikon roda gigi) -> Voice & Video.",
                ))
                .size(13.5)
                .color(pal.ink),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(l.t(
                    "2. Under Input Device, select \"CABLE Output (VB-Audio Virtual Cable)\".",
                    "2. Pada bagian Input Device, pilih \"CABLE Output (VB-Audio Virtual Cable)\".",
                ))
                .size(13.5)
                .color(pal.ink),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(l.t(
                    "3. Under Output Device, keep your normal headset/speaker selected.",
                    "3. Pada Output Device, biarkan tetap headset normal Anda.",
                ))
                .size(13.5)
                .color(pal.ink),
            );
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(l.t(
                    "Tip: If \"Cleaner\" is enabled in Rizuka, turn off Discord's built-in noise suppression so music/soundboard clips aren't cut off.",
                    "Tips: Jika memakai \"Pembersih suara\" di Rizuka, Anda boleh mematikan peredam bising bawaan Discord supaya suara musik/soundboard tidak terpotong.",
                ))
                .size(13.0)
                .color(pal.mut_),
            );
        }
    }

    ui.add_space(24.0);
    draw_divider(ui, content_w, pal);
    ui.add_space(14.0);

    ui.horizontal(|ui| {
        if step_idx > 1
            && flat_action_button(ui, l.t("Back", "Kembali"), 84.0, false, false, pal).clicked()
        {
            state.step = step_idx - 1;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if step_idx < 5 {
                if flat_action_button(ui, l.t("Next", "Lanjut"), 88.0, false, false, pal).clicked()
                {
                    state.step = step_idx + 1;
                }
            } else if flat_action_button(ui, l.t("Finish", "Selesai"), 88.0, false, false, pal)
                .clicked()
            {
                output = WizardOutput::Finished;
            }
        });
    });

    output
}

fn selectable_row(
    ui: &mut egui::Ui,
    width: f32,
    text: &str,
    selected: bool,
    pal: Palette,
) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::Vec2::new(width, 32.0), egui::Sense::click());
    let bg = if selected {
        pal.acc_dim
    } else if resp.hovered() {
        pal.hi
    } else {
        pal.panel_alt
    };
    let border = if selected { pal.acc } else { pal.line };
    let painter = ui.painter();
    painter.rect_filled(rect, egui::CornerRadius::same(5), bg);
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(5),
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    painter.text(
        egui::Pos2::new(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::new(13.5, egui::FontFamily::Proportional),
        if selected { pal.acc } else { pal.ink },
    );
    if resp.hovered() {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}
