use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Pos2, Rect, Response,
    Sense, Stroke, StrokeKind, Vec2,
};

/// Palet warna Studio Gelap Elegan & Studio Terang Tajam sesuai `design/Rizuka-Studio.html`.
#[derive(Copy, Clone, Debug)]
pub struct Palette {
    pub dark: bool,
    pub panel: Color32,
    pub panel_alt: Color32,
    pub ink: Color32,
    pub mut_: Color32,
    pub line: Color32,
    pub line_strong: Color32,
    pub hi: Color32,
    pub acc: Color32,
    pub acc_dim: Color32,
    pub warn: Color32,
    pub warn_dim: Color32,
    pub bad: Color32,
    pub bad_dim: Color32,
    pub inv: Color32,
    pub seg_off: Color32,
}

impl Palette {
    pub const LIGHT: Self = Self {
        dark: false,
        panel: Color32::from_rgb(0xf7, 0xf7, 0xf3),
        panel_alt: Color32::from_rgb(0xea, 0xea, 0xe3),
        ink: Color32::from_rgb(0x17, 0x18, 0x16),
        mut_: Color32::from_rgb(0x65, 0x67, 0x60),
        line: Color32::from_rgb(0xd6, 0xd7, 0xcf),
        line_strong: Color32::from_rgb(0xb4, 0xb6, 0xad),
        hi: Color32::from_rgb(0xe1, 0xe1, 0xd9),
        acc: Color32::from_rgb(0x18, 0x7a, 0x52),
        acc_dim: Color32::from_rgb(0xde, 0xec, 0xe4),
        warn: Color32::from_rgb(0xb7, 0x79, 0x1f),
        warn_dim: Color32::from_rgb(0xf2, 0xe8, 0xd2),
        bad: Color32::from_rgb(0xc7, 0x32, 0x2a),
        bad_dim: Color32::from_rgb(0xf3, 0xde, 0xdb),
        inv: Color32::from_rgb(0xf7, 0xf7, 0xf3),
        seg_off: Color32::from_rgb(0xdc, 0xdc, 0xd4),
    };

    pub const DARK: Self = Self {
        dark: true,
        panel: Color32::from_rgb(0x14, 0x16, 0x19),
        panel_alt: Color32::from_rgb(0x1a, 0x1d, 0x22),
        ink: Color32::from_rgb(0xf3, 0xf3, 0xef),
        mut_: Color32::from_rgb(0x8e, 0x93, 0x9d),
        line: Color32::from_rgb(0x26, 0x2a, 0x31),
        line_strong: Color32::from_rgb(0x3a, 0x40, 0x4a),
        hi: Color32::from_rgb(0x21, 0x25, 0x2c),
        acc: Color32::from_rgb(0x2f, 0xd4, 0x8f),
        acc_dim: Color32::from_rgb(0x16, 0x2d, 0x24),
        warn: Color32::from_rgb(0xe5, 0xa5, 0x35),
        warn_dim: Color32::from_rgb(0x2e, 0x25, 0x16),
        bad: Color32::from_rgb(0xe5, 0x48, 0x4d),
        bad_dim: Color32::from_rgb(0x2f, 0x19, 0x1c),
        inv: Color32::from_rgb(0x0d, 0x0e, 0x10),
        seg_off: Color32::from_rgb(0x20, 0x23, 0x29),
    };

    pub fn from_dark(dark: bool) -> Self {
        if dark { Self::DARK } else { Self::LIGHT }
    }
}

/// Menyematkan tepat 1 file font Geist (SIL OFL) ke `egui` tanpa membawa font bawaan `eframe`
/// agar ukuran `.exe` lebih kecil ~1,5 MB dan hemat RAM atlas tekstur GPU.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::empty();
    let geist_bytes = include_bytes!("../../../assets/fonts/Geist-Regular.ttf");
    fonts.font_data.insert(
        "Geist".to_owned(),
        FontData::from_static(geist_bytes).into(),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .push("Geist".to_owned());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .push("Geist".to_owned());
    ctx.set_fonts(fonts);
}

/// Menerapkan gaya konsol Studio tajam & palet warna ke konteks `egui`.
pub fn apply_theme(ctx: &egui::Context, pal: Palette) {
    let mut style = (*ctx.global_style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 4.0);
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::new(12.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(15.0, FontFamily::Proportional),
    );

    let mut visuals = if pal.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = pal.panel;
    visuals.window_fill = pal.panel;
    visuals.faint_bg_color = pal.panel_alt;
    visuals.extreme_bg_color = pal.panel_alt;
    visuals.override_text_color = Some(pal.ink);
    visuals.window_stroke = Stroke::new(1.0, pal.line_strong);
    visuals.window_corner_radius = CornerRadius::same(7);
    visuals.window_shadow = egui::epaint::Shadow::NONE;
    visuals.popup_shadow = egui::epaint::Shadow::NONE;
    visuals.selection.bg_fill = pal.acc_dim;
    visuals.selection.stroke = Stroke::new(1.0, pal.acc);

    visuals.widgets.noninteractive.bg_fill = pal.panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.line);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.ink);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(5);

    visuals.widgets.inactive.bg_fill = pal.panel_alt;
    visuals.widgets.inactive.weak_bg_fill = pal.panel_alt;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.line_strong);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.ink);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);

    visuals.widgets.hovered.bg_fill = pal.hi;
    visuals.widgets.hovered.weak_bg_fill = pal.hi;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.ink);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, pal.ink);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);

    visuals.widgets.active.bg_fill = pal.hi;
    visuals.widgets.active.weak_bg_fill = pal.hi;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, pal.acc);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, pal.ink);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);

    style.visuals = visuals;
    ctx.set_global_style(style);
}

/// Garis pemisah horizontal tipis `1px`.
pub fn draw_divider(ui: &mut egui::Ui, width: f32, pal: Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(1.0), 1.0), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.center().y),
            Pos2::new(rect.right(), rect.center().y),
        ],
        Stroke::new(1.0, pal.line),
    );
}

/// Pil status koneksi di header konsol (`● Siap ke Discord`, `● Mic virtual dibisukan`, dll.).
pub fn status_pill(
    ui: &mut egui::Ui,
    text: &str,
    is_danger: bool,
    is_warning: bool,
    pal: Palette,
) {
    let (fg, bg) = if is_danger {
        (pal.bad, pal.bad_dim)
    } else if is_warning {
        (pal.warn, pal.warn_dim)
    } else {
        (pal.acc, pal.acc_dim)
    };
    let font = egui::FontId::new(12.5, FontFamily::Proportional);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font.clone(), fg));
    let w = galley.size().x + 32.0;
    let h = 23.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(12), bg);
    painter.circle_filled(Pos2::new(rect.left() + 12.0, rect.center().y), 3.5, fg);
    painter.text(
        Pos2::new(rect.left() + 21.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        font,
        fg,
    );
}

/// Slider presisi Studio (`3px` track + kenop bulat `13px`) rentang `0..=100%`.
pub fn flat_slider(
    ui: &mut egui::Ui,
    width: f32,
    value_pct: &mut u8,
    pal: Palette,
) -> Response {
    flat_slider_range(ui, width, value_pct, 100, pal)
}

/// Slider presisi Studio dengan batas maksimum kustom (misal `150%` untuk boost Mic).
pub fn flat_slider_range(
    ui: &mut egui::Ui,
    width: f32,
    value_pct: &mut u8,
    max_pct: u8,
    pal: Palette,
) -> Response {
    let max_u8 = max_pct.max(1);
    let max_f = max_u8 as f32;
    let desired = Vec2::new(width.max(40.0), 16.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click_and_drag());
    let radius = 6.5_f32;
    let track_left = rect.left() + radius;
    let track_right = (rect.right() - radius).max(track_left + 1.0);
    let track_w = track_right - track_left;

    if (resp.dragged() || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let t = ((pos.x - track_left) / track_w).clamp(0.0, 1.0);
        let next = (t * max_f).round() as u8;
        if next != *value_pct {
            *value_pct = next;
            resp.mark_changed();
        }
    }

    if resp.has_focus() {
        let step: i16 = ui.input(|i| {
            if i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowUp) {
                5
            } else if i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowDown) {
                -5
            } else {
                0
            }
        });
        if step != 0 {
            let next = ((*value_pct as i16) + step).clamp(0, max_u8 as i16) as u8;
            if next != *value_pct {
                *value_pct = next;
                resp.mark_changed();
            }
        }
    }

    let t = (*value_pct as f32 / max_f).clamp(0.0, 1.0);
    let cy = rect.center().y;
    let knob_x = track_left + track_w * t;
    let painter = ui.painter();

    let track_bg = Rect::from_min_max(
        Pos2::new(track_left, cy - 1.5),
        Pos2::new(track_right, cy + 1.5),
    );
    painter.rect_filled(track_bg, CornerRadius::same(2), pal.line_strong);

    if max_u8 > 100 {
        // Tandai batas normal 100% dengan garis tipis dan warnai zona boost (>100%) dengan amber.
        let unity_x = track_left + track_w * (100.0 / max_f);
        let normal_end = knob_x.min(unity_x);
        if normal_end > track_left + 0.5 {
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(track_left, cy - 1.5),
                    Pos2::new(normal_end, cy + 1.5),
                ),
                CornerRadius::same(2),
                pal.ink,
            );
        }
        if knob_x > unity_x + 0.5 {
            painter.rect_filled(
                Rect::from_min_max(
                    Pos2::new(unity_x, cy - 1.5),
                    Pos2::new(knob_x, cy + 1.5),
                ),
                CornerRadius::same(2),
                pal.warn,
            );
        }
        painter.line_segment(
            [Pos2::new(unity_x, cy - 4.5), Pos2::new(unity_x, cy + 4.5)],
            Stroke::new(1.0, pal.mut_),
        );
    } else if knob_x > track_left + 0.5 {
        let track_fg = Rect::from_min_max(
            Pos2::new(track_left, cy - 1.5),
            Pos2::new(knob_x, cy + 1.5),
        );
        painter.rect_filled(track_fg, CornerRadius::same(2), pal.ink);
    }

    let knob_col = if max_u8 > 100 && *value_pct > 100 {
        pal.warn
    } else {
        pal.ink
    };
    let knob_center = Pos2::new(knob_x, cy);
    painter.circle_filled(knob_center, radius, knob_col);
    painter.circle_stroke(knob_center, radius, Stroke::new(1.5, pal.panel));
    if resp.hovered() || resp.dragged() || resp.has_focus() {
        painter.circle_stroke(knob_center, radius + 2.0, Stroke::new(1.5, pal.acc));
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    resp
}

/// Level meter LED 18 segmen (hijau → kuning puncak → merah puncak) sesuai `Rizuka-Studio.html`.
pub fn vu_meter_bar(ui: &mut egui::Ui, width: f32, level: f32, pal: Palette) {
    const SEGMENTS: usize = 18;
    const GAP: f32 = 2.0;

    let w = width.max(40.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 4.0), Sense::hover());
    let painter = ui.painter();

    let seg_w = ((rect.width() - GAP * (SEGMENTS as f32 - 1.0)) / SEGMENTS as f32).max(1.5);
    let lit = (level.clamp(0.0, 1.0) * SEGMENTS as f32).round() as usize;

    for i in 0..SEGMENTS {
        let x0 = rect.left() + i as f32 * (seg_w + GAP);
        let x1 = (x0 + seg_w).min(rect.right());
        let seg_rect = Rect::from_min_max(Pos2::new(x0, rect.top()), Pos2::new(x1, rect.bottom()));
        let col = if i < lit {
            if i >= 15 {
                pal.bad
            } else if i >= 12 {
                pal.warn
            } else {
                pal.acc
            }
        } else {
            pal.seg_off
        };
        painter.rect_filled(seg_rect, CornerRadius::same(1), col);
    }
}

/// Tombol aksi Studio tinggi 28px radius 5px untuk "Bisu" / "Panik" / "Stop semua".
pub fn flat_action_button(
    ui: &mut egui::Ui,
    label: &str,
    width: f32,
    active_danger: bool,
    danger_text_only: bool,
    pal: Palette,
) -> Response {
    let w = width.max(40.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    let hovered = resp.hovered();

    let (fill, stroke_col, text_col) = if active_danger {
        (pal.bad, pal.bad, Color32::WHITE)
    } else if danger_text_only {
        if hovered {
            (pal.bad, pal.bad, Color32::WHITE)
        } else {
            (pal.bad_dim, pal.bad.gamma_multiply(0.65), pal.bad)
        }
    } else if hovered {
        (pal.hi, pal.ink, pal.ink)
    } else {
        (pal.panel_alt, pal.line_strong, pal.mut_)
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(5), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0, stroke_col),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::new(12.5, FontFamily::Proportional),
        text_col,
    );

    if hovered {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Tombol taktil 4×2 untuk preset Voice Changer.
pub fn studio_voice_button(
    ui: &mut egui::Ui,
    width: f32,
    label: &str,
    active: bool,
    pal: Palette,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(52.0), 38.0), Sense::click());
    let hovered = resp.hovered();

    let (fill, stroke_col, text_col) = if active {
        (pal.ink, pal.ink, pal.inv)
    } else if hovered {
        (pal.hi, pal.line_strong, pal.ink)
    } else {
        (pal.panel_alt, pal.line, pal.mut_)
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(5), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0, stroke_col),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::new(13.0, FontFamily::Proportional),
        text_col,
    );

    if hovered {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Teks tautan / aksi ringan untuk header ("Pengaturan", "Tema") dan opsi sub-slot.
pub fn flat_link(
    ui: &mut egui::Ui,
    text: &str,
    color: Color32,
    hover_color: Color32,
    underline: bool,
) -> Response {
    let font = egui::FontId::new(13.0, FontFamily::Proportional);
    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font.clone(), color));
    let size = Vec2::new(galley.size().x + 2.0, galley.size().y + 4.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let col = if resp.hovered() { hover_color } else { color };
    let text_pos = Pos2::new(rect.left() + 1.0, rect.top() + 1.0);
    ui.painter()
        .text(text_pos, egui::Align2::LEFT_TOP, text, font, col);
    if underline {
        let y = rect.bottom() - 1.5;
        ui.painter().line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.2, col),
        );
    }
    if resp.hovered() {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Tombol pad soundboard Studio tinggi 50px radius 5px dengan badge hotkey, mode hapus, & kilatan `.hit`.
#[allow(clippy::too_many_arguments)]
pub fn flat_sound_pad(
    ui: &mut egui::Ui,
    width: f32,
    name: &str,
    hotkey: &str,
    hit_flash: bool,
    is_playing: bool,
    is_add_btn: bool,
    delete_mode: bool,
    pal: Palette,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(60.0), 50.0), Sense::click());
    let hovered = resp.hovered();

    let (bg, border, fg, hk_bg, hk_border, hk_fg) = if hit_flash && !delete_mode {
        (pal.ink, pal.ink, pal.inv, pal.ink, pal.inv, pal.inv)
    } else if is_add_btn {
        (
            if hovered { pal.hi } else { Color32::TRANSPARENT },
            if hovered { pal.line_strong } else { pal.line },
            if hovered { pal.ink } else { pal.mut_ },
            Color32::TRANSPARENT,
            Color32::TRANSPARENT,
            pal.mut_,
        )
    } else if delete_mode {
        (
            if hovered { pal.bad_dim } else { pal.panel_alt },
            if hovered { pal.bad } else { pal.bad.gamma_multiply(0.55) },
            if hovered { pal.bad } else { pal.ink },
            if hovered { pal.bad } else { pal.bad_dim },
            pal.bad.gamma_multiply(0.75),
            if hovered { Color32::WHITE } else { pal.bad },
        )
    } else if hovered {
        (pal.hi, pal.line_strong, pal.ink, pal.panel, pal.line_strong, pal.mut_)
    } else {
        (pal.panel_alt, pal.line, pal.ink, pal.panel, pal.line, pal.mut_)
    };

    let painter = ui.painter();
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same(5), bg);
    }

    if is_add_btn {
        draw_dashed_border(painter, rect, Stroke::new(1.0, border));
    } else {
        painter.rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
    }

    if is_playing && !hit_flash && !is_add_btn {
        let bar = Rect::from_min_max(
            Pos2::new(rect.left() + 4.0, rect.bottom() - 2.5),
            Pos2::new(rect.right() - 4.0, rect.bottom() - 0.5),
        );
        painter.rect_filled(bar, CornerRadius::same(1), pal.acc);
    }

    if is_add_btn {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            name,
            egui::FontId::new(13.0, FontFamily::Proportional),
            fg,
        );
    } else {
        let hk_font = egui::FontId::new(11.0, FontFamily::Proportional);
        let mut right_limit = rect.right() - 10.0;
        let badge_text = if delete_mode { "X" } else { hotkey };

        if !badge_text.is_empty() {
            let hk_galley =
                ui.fonts_mut(|f| f.layout_no_wrap(badge_text.to_owned(), hk_font.clone(), hk_fg));
            let badge_w = hk_galley.size().x + 10.0;
            let badge_h = 18.0;
            let badge_rect = Rect::from_min_max(
                Pos2::new(rect.right() - 10.0 - badge_w, rect.center().y - badge_h * 0.5),
                Pos2::new(rect.right() - 10.0, rect.center().y + badge_h * 0.5),
            );
            painter.rect_filled(badge_rect, CornerRadius::same(3), hk_bg);
            painter.rect_stroke(
                badge_rect,
                CornerRadius::same(3),
                Stroke::new(1.0, hk_border),
                StrokeKind::Inside,
            );
            painter.text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                badge_text,
                hk_font,
                hk_fg,
            );
            right_limit = badge_rect.left() - 6.0;
        }

        let name_clip = Rect::from_min_max(
            Pos2::new(rect.left() + 10.0, rect.top()),
            Pos2::new(right_limit.max(rect.left() + 24.0), rect.bottom()),
        );
        painter.with_clip_rect(name_clip).text(
            Pos2::new(rect.left() + 11.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            name,
            egui::FontId::new(13.5, FontFamily::Proportional),
            fg,
        );
    }

    if hovered {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn draw_dashed_border(painter: &egui::Painter, rect: Rect, stroke: Stroke) {
    let r = rect.shrink(0.5);
    let dash = 5.0_f32;
    let gap = 4.0_f32;
    let step = dash + gap;

    let mut x = r.left() + 4.0;
    while x < r.right() - 4.0 {
        let x2 = (x + dash).min(r.right() - 4.0);
        painter.line_segment([Pos2::new(x, r.top()), Pos2::new(x2, r.top())], stroke);
        painter.line_segment([Pos2::new(x, r.bottom()), Pos2::new(x2, r.bottom())], stroke);
        x += step;
    }

    let mut y = r.top() + 4.0;
    while y < r.bottom() - 4.0 {
        let y2 = (y + dash).min(r.bottom() - 4.0);
        painter.line_segment([Pos2::new(r.left(), y), Pos2::new(r.left(), y2)], stroke);
        painter.line_segment([Pos2::new(r.right(), y), Pos2::new(r.right(), y2)], stroke);
        y += step;
    }
}
