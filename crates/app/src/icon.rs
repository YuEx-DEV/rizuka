use eframe::egui;

/// Menghasilkan piksel RGBA 32x32 untuk ikon jendela & System Tray Rizuka
/// (kotak gelap membulat dengan 3 bilah suara, selaras dengan `assets/rizuka.ico`).
pub fn build_rizuka_icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut pixels = vec![0u8; (size * size * 4) as usize];

    for py in 0..size {
        for px in 0..size {
            let x = px as f32 + 0.5;
            let y = py as f32 + 0.5;
            let idx = ((py * size + px) * 4) as usize;

            let pad = s * 0.06;
            let radius = s * 0.22;
            let dist_box = rounded_rect_sdf(x, y, pad, pad, s - 2.0 * pad, s - 2.0 * pad, radius);
            let bg_alpha = (0.5 - dist_box).clamp(0.0, 1.0);
            if bg_alpha <= 0.0 {
                continue;
            }

            // Warna dasar #1c1c1a dengan bingkai tipis #3a3a35.
            let border = dist_box > -(s * 0.045);
            let mut r = if border { 58.0 } else { 28.0 };
            let mut g = if border { 58.0 } else { 28.0 };
            let mut b = if border { 53.0 } else { 26.0 };

            let bar_w = (s * 0.13).max(2.0);
            let gap = s * 0.09;
            let cx = s * 0.5;
            let cy = s * 0.5;
            let bars = [
                (cx - bar_w * 1.5 - gap, s * 0.34, [244.0_f32, 244.0, 241.0]),
                (cx - bar_w * 0.5, s * 0.56, [79.0_f32, 192.0, 138.0]),
                (cx + bar_w * 0.5 + gap, s * 0.42, [244.0_f32, 244.0, 241.0]),
            ];

            for (bx, bh, color) in bars {
                let by = cy - bh * 0.5;
                let br = bar_w.min(bh) * 0.45;
                let d = rounded_rect_sdf(x, y, bx, by, bar_w, bh, br);
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    r = r * (1.0 - cov) + color[0] * cov;
                    g = g * (1.0 - cov) + color[1] * cov;
                    b = b * (1.0 - cov) + color[2] * cov;
                }
            }

            pixels[idx] = r.round().clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = b.round().clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = (bg_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    pixels
}

pub fn build_egui_icon() -> egui::IconData {
    let size = 32;
    egui::IconData {
        rgba: build_rizuka_icon_rgba(size),
        width: size,
        height: size,
    }
}

pub fn build_tray_icon() -> Result<tray_icon::Icon, String> {
    let size = 32;
    tray_icon::Icon::from_rgba(build_rizuka_icon_rgba(size), size, size)
        .map_err(|e| format!("Gagal membuat ikon tray: {e}"))
}

fn rounded_rect_sdf(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let hx = (w * 0.5 - r).max(0.0);
    let hy = (h * 0.5 - r).max(0.0);
    let dx = (px - cx).abs() - hx;
    let dy = (py - cy).abs() - hy;
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inside = dx.max(dy).min(0.0);
    outside + inside - r
}
