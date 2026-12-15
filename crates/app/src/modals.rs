use eframe::egui::{self, CornerRadius, Margin, Stroke, Vec2};
use rizuka_engine::{AudioAppInfo, is_chat_app_exe};
use rizuka_soundboard::SoundPlayMode;

use crate::config::{Language, PadModeSetting};
use crate::shared::capture_egui_hotkey;
use crate::theme::{Palette, draw_divider, flat_action_button, flat_link, flat_slider};

#[derive(Clone)]
pub struct EditingPadState {
    pub slot_id: u32,
    pub name: String,
    pub hotkey: String,
    pub volume_pct: u8,
    pub mode: PadModeSetting,
    pub capturing_hotkey: bool,
}

#[derive(Default)]
pub struct AppPickerOutcome {
    pub closed: bool,
    pub refresh_requested: bool,
    pub apps_changed: bool,
}

#[derive(Copy, Clone, Eq, PartialEq)]
pub enum EditPadOutcome {
    Open,
    Closed,
    Save,
    Delete,
}

fn modal_frame(pal: Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(pal.panel)
        .stroke(Stroke::new(1.0, pal.line_strong))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(18, 16))
}

/// Menggambar latar gelap transparan di belakang dialog modal. Mengembalikan `true` jika diklik.
pub fn render_modal_backdrop(ctx: &egui::Context, pal: Palette) -> bool {
    let mut clicked = false;
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("rizuka_popup_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            let dim = if pal.dark {
                egui::Color32::from_black_alpha(145)
            } else {
                egui::Color32::from_black_alpha(80)
            };
            ui.painter().rect_filled(rect, CornerRadius::ZERO, dim);
            if resp.clicked() {
                clicked = true;
            }
        });
    clicked
}

pub fn render_app_picker_modal(
    ctx: &egui::Context,
    pal: Palette,
    l: Language,
    inv_apps: &[AudioAppInfo],
    selected_exes: &mut Vec<String>,
    backdrop_clicked: bool,
) -> AppPickerOutcome {
    let mut out = AppPickerOutcome {
        closed: backdrop_clicked || ctx.input(|i| i.key_pressed(egui::Key::Escape)),
        ..Default::default()
    };
    let inner_w = (ctx.content_rect().width() - 72.0).clamp(300.0, 400.0);

    egui::Area::new(egui::Id::unique("rizuka_modal_app_picker"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            modal_frame(pal).show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);

                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(l.t("Pick Apps (IN 2)", "Pilih Aplikasi (IN 2)"))
                            .size(15.0)
                            .strong()
                            .color(pal.ink),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_link(ui, l.t("Close", "Tutup"), pal.mut_, pal.ink, false).clicked()
                        {
                            out.closed = true;
                        }
                    });
                });
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(l.t(
                        "Select apps whose audio should be sent to Virtual Mic:",
                        "Pilih aplikasi yang suaranya ingin ikut dikirim ke Mic Virtual:",
                    ))
                    .size(13.0)
                    .color(pal.mut_),
                );
                ui.add_space(6.0);
                if flat_link(
                    ui,
                    l.t("Refresh app list", "Muat ulang daftar aplikasi"),
                    pal.acc,
                    pal.ink,
                    false,
                )
                .clicked()
                {
                    out.refresh_requested = true;
                }
                ui.add_space(8.0);
                draw_divider(ui, inner_w, pal);
                ui.add_space(8.0);

                let mut items: Vec<AudioAppInfo> = inv_apps.to_vec();
                for exe in selected_exes.iter() {
                    if !items.iter().any(|a| a.exe_name.eq_ignore_ascii_case(exe)) {
                        items.push(AudioAppInfo {
                            exe_name: exe.clone(),
                            display_name: exe.strip_suffix(".exe").unwrap_or(exe).to_string(),
                            is_playing: false,
                            peak: 0.0,
                            is_chat_app: is_chat_app_exe(exe),
                        });
                    }
                }

                egui::ScrollArea::vertical()
                    .id_salt("app_picker_scroll")
                    .min_scrolled_height(160.0)
                    .max_height(220.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_min_width(inner_w);
                        if items.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(l.t(
                                    "No other apps are currently playing audio.",
                                    "Belum ada aplikasi lain yang sedang mengeluarkan suara.",
                                ))
                                .size(13.0)
                                .color(pal.mut_),
                            );
                            ui.add_space(4.0);
                        } else {
                            for app in &items {
                                let mut checked = selected_exes
                                    .iter()
                                    .any(|e| e.eq_ignore_ascii_case(&app.exe_name));
                                let tag = if app.is_playing {
                                    l.t(" (playing)", " (sedang bunyi)")
                                } else {
                                    ""
                                };
                                let lbl = format!("{}{}", app.display_name, tag);
                                if ui.checkbox(&mut checked, lbl).changed() {
                                    if checked {
                                        if !selected_exes
                                            .iter()
                                            .any(|e| e.eq_ignore_ascii_case(&app.exe_name))
                                        {
                                            selected_exes.push(app.exe_name.clone());
                                        }
                                    } else {
                                        selected_exes
                                            .retain(|e| !e.eq_ignore_ascii_case(&app.exe_name));
                                    }
                                    out.apps_changed = true;
                                }
                                ui.add_space(4.0);
                            }
                        }
                    });

                if selected_exes.iter().any(|e| is_chat_app_exe(e)) {
                    ui.add_space(8.0);
                    egui::Frame::new()
                        .fill(pal.bad_dim)
                        .stroke(Stroke::new(1.0, pal.bad.gamma_multiply(0.7)))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_min_width(inner_w - 20.0);
                            ui.label(
                                egui::RichText::new(format!(
                                    "{}: {}",
                                    l.t("Warning", "Peringatan"),
                                    l.chat_echo_warning()
                                ))
                                .size(12.5)
                                .color(pal.bad),
                            );
                        });
                }

                ui.add_space(12.0);
                draw_divider(ui, inner_w, pal);
                ui.add_space(10.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if flat_action_button(ui, l.t("Done", "Selesai"), 88.0, false, false, pal)
                        .clicked()
                    {
                        out.closed = true;
                    }
                });
            });
        });

    out
}

pub fn render_edit_pad_modal(
    ctx: &egui::Context,
    pal: Palette,
    l: Language,
    edit: &mut EditingPadState,
    backdrop_clicked: bool,
) -> EditPadOutcome {
    let mut out = if backdrop_clicked {
        EditPadOutcome::Closed
    } else {
        EditPadOutcome::Open
    };
    let inner_w = (ctx.content_rect().width() - 72.0).clamp(300.0, 380.0);
    let label_w = 64.0;
    let field_w = (inner_w - label_w - 10.0).max(160.0);

    if edit.capturing_hotkey {
        if let Some(cap) = capture_egui_hotkey(ctx) {
            if let Some(hk) = cap {
                edit.hotkey = hk;
            }
            edit.capturing_hotkey = false;
        }
    } else if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        out = EditPadOutcome::Closed;
    }

    egui::Area::new(egui::Id::unique("rizuka_modal_edit_pad"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            modal_frame(pal).show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);

                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(l.t("Edit Soundboard Pad", "Atur Pad Soundboard"))
                            .size(15.0)
                            .strong()
                            .color(pal.ink),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_link(ui, l.t("Close", "Tutup"), pal.mut_, pal.ink, false).clicked()
                        {
                            out = EditPadOutcome::Closed;
                        }
                    });
                });
                ui.add_space(10.0);
                draw_divider(ui, inner_w, pal);
                ui.add_space(12.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.allocate_ui_with_layout(
                        Vec2::new(label_w, 26.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label(
                                egui::RichText::new(l.t("Name", "Nama"))
                                    .size(13.0)
                                    .color(pal.mut_),
                            );
                        },
                    );
                    ui.add(egui::TextEdit::singleline(&mut edit.name).desired_width(field_w));
                });
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.allocate_ui_with_layout(
                        Vec2::new(label_w, 28.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label(egui::RichText::new("Hotkey").size(13.0).color(pal.mut_));
                        },
                    );
                    let hk_lbl = if edit.capturing_hotkey {
                        l.t("Press a key...", "Tekan tombol...").to_string()
                    } else if edit.hotkey.is_empty() {
                        l.t("Not set", "Tidak disetel").to_string()
                    } else {
                        edit.hotkey.clone()
                    };
                    if flat_action_button(ui, &hk_lbl, 144.0, false, false, pal).clicked() {
                        edit.capturing_hotkey = !edit.capturing_hotkey;
                    }
                    if !edit.hotkey.is_empty()
                        && flat_link(ui, l.t("Clear", "Hapus"), pal.mut_, pal.bad, false).clicked()
                    {
                        edit.hotkey.clear();
                    }
                });
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.allocate_ui_with_layout(
                        Vec2::new(label_w, 24.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label(egui::RichText::new("Volume").size(13.0).color(pal.mut_));
                        },
                    );
                    let slider_w = (field_w - 46.0).max(110.0);
                    flat_slider(ui, slider_w, &mut edit.volume_pct, pal);
                    ui.allocate_ui_with_layout(
                        Vec2::new(36.0, 24.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.label(
                                egui::RichText::new(format!("{}%", edit.volume_pct))
                                    .size(13.0)
                                    .color(pal.mut_),
                            );
                        },
                    );
                });

                ui.add_space(12.0);
                draw_divider(ui, inner_w, pal);
                ui.add_space(10.0);

                ui.label(
                    egui::RichText::new(l.t("Playback mode", "Mode saat dipencet"))
                        .size(13.0)
                        .color(pal.mut_),
                );
                ui.add_space(4.0);
                for mode in [
                    SoundPlayMode::StopIfPlaying,
                    SoundPlayMode::Overlap,
                    SoundPlayMode::Loop,
                ] {
                    let m_set = PadModeSetting::from(mode);
                    let mut active = edit.mode == m_set;
                    if ui
                        .radio_value(&mut active, true, l.pad_mode_name(mode))
                        .clicked()
                    {
                        edit.mode = m_set;
                    }
                    ui.add_space(2.0);
                }

                ui.add_space(12.0);
                draw_divider(ui, inner_w, pal);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if flat_action_button(
                        ui,
                        l.t("Delete Pad", "Hapus Pad"),
                        94.0,
                        false,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        out = EditPadOutcome::Delete;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if flat_action_button(ui, l.t("Save", "Simpan"), 88.0, false, false, pal)
                            .clicked()
                        {
                            out = EditPadOutcome::Save;
                        }
                    });
                });
            });
        });

    out
}
