//! The SuperZip app icon, drawn in code.
//!
//! Self-contained on purpose (std only): `build.rs` includes this file to
//! embed the icon into `superzip.exe`, and the app uses it for the window
//! and taskbar icon, so both always match.

/// RGBA pixels (unpremultiplied) of the app icon at `size`×`size`.
pub fn render_icon(size: u32) -> Vec<u8> {
    let n = size as usize;
    let detail = size >= 40;
    // More samples for small icons, where every edge pixel matters.
    let ss: usize = if size <= 32 { 6 } else if size <= 128 { 4 } else { 3 };
    let mut out = vec![0u8; n * n * 4];
    for py in 0..n {
        for px in 0..n {
            let mut acc = [0.0f32; 4]; // premultiplied
            for sy in 0..ss {
                for sx in 0..ss {
                    // Map the sample to [-1, 1] icon space.
                    let x = ((px as f32 + (sx as f32 + 0.5) / ss as f32) / size as f32) * 2.0 - 1.0;
                    let y = ((py as f32 + (sy as f32 + 0.5) / ss as f32) / size as f32) * 2.0 - 1.0;
                    let c = icon_sample(x, y, detail);
                    acc[0] += c[0] * c[3];
                    acc[1] += c[1] * c[3];
                    acc[2] += c[2] * c[3];
                    acc[3] += c[3];
                }
            }
            let k = (ss * ss) as f32;
            let a = acc[3] / k;
            let i = (py * n + px) * 4;
            if a > 0.0 {
                out[i] = (acc[0] / acc[3] * 255.0).round().clamp(0.0, 255.0) as u8;
                out[i + 1] = (acc[1] / acc[3] * 255.0).round().clamp(0.0, 255.0) as u8;
                out[i + 2] = (acc[2] / acc[3] * 255.0).round().clamp(0.0, 255.0) as u8;
            }
            out[i + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Signed distance to a rounded box centred at (cx, cy).
fn sd_round_box(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (x - cx).abs() - (hw - r);
    let qy = (y - cy).abs() - (hh - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Paint `top` (with alpha `a`) over `base`.
fn over(base: [f32; 3], top: [f32; 3], a: f32) -> [f32; 3] {
    mix(base, top, a)
}

fn rgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

/// Colour (RGB + coverage) of the icon at one point of [-1, 1]² space.
fn icon_sample(x: f32, y: f32, detail: bool) -> [f32; 4] {
    // Squircle tile (superellipse, n = 5), a little inset from the edge.
    let r = 0.94;
    let e = 5.0;
    if (x / r).abs().powf(e) + (y / r).abs().powf(e) > 1.0 {
        return [0.0; 4];
    }
    // Diagonal gradient: sky blue at the top-left to violet bottom-right.
    let t = ((x + y) * 0.5 + 1.0) * 0.5;
    let mut c = mix(rgb(56, 152, 255), rgb(118, 74, 240), t);
    // Soft sheen across the upper half.
    let sheen = ((-y - 0.05) * 0.9).clamp(0.0, 1.0) * 0.16;
    c = over(c, [1.0, 1.0, 1.0], sheen);

    let ink = rgb(76, 64, 214); // zipper, slider and tab
    let white = rgb(255, 255, 255);
    let fold_col = rgb(208, 216, 250);

    // A page with a folded top-right corner.
    let (hw, hh, pr) = (0.47, 0.68, 0.10);
    let fold = 0.30;
    let (fx, fy) = (hw - fold, -hh + fold); // where the fold starts
    let in_corner = x > fx && y < fy;
    let corner_d = (x - fx) + (fy - y); // > fold: cut away
    let page = |x: f32, y: f32| sd_round_box(x, y, 0.0, 0.0, hw, hh, pr);

    // Soft drop shadow under the page.
    let sh = sd_round_box(x, y, 0.03, 0.08, hw, hh, pr + 0.04);
    let sh_a = (1.0 - ((sh + 0.02) / 0.18).clamp(0.0, 1.0)).powi(2) * 0.32;
    if !(in_corner && corner_d > fold) {
        c = over(c, rgb(30, 20, 90), sh_a);
    }

    if page(x, y) <= 0.0 && !(in_corner && corner_d > fold) {
        c = white;
        // Gentle shading toward the bottom for depth.
        c = over(c, rgb(214, 222, 248), ((y + 0.1) / hh * 0.45).clamp(0.0, 0.32));
        // The dog-ear itself, with a thin shadow along its diagonal.
        if in_corner {
            c = fold_col;
            if fold - corner_d < 0.035 {
                c = over(c, rgb(150, 140, 230), 0.6);
            }
        }
    }

    // Zipper from the top edge down to the slider.
    let z_top = -hh;
    let z_bot = 0.20;
    if y >= z_top && y <= z_bot {
        if detail {
            // Interlocking teeth alternating left and right of centre.
            let pitch = 0.088;
            let k = ((y - z_top) / pitch).floor();
            let in_tooth = (y - z_top) - k * pitch < pitch * 0.58;
            let left = (k as i32) % 2 == 0;
            let tw = 0.11;
            if in_tooth && ((left && x >= -tw && x <= 0.018) || (!left && x <= tw && x >= -0.018)) {
                c = ink;
            }
        } else if x.abs() <= 0.095 {
            c = ink;
        }
    }

    // Slider with the pull tab hanging below it.
    let sy = z_bot + 0.07;
    if sd_round_box(x, y, 0.0, sy, 0.14, 0.085, 0.06) <= 0.0 {
        c = ink;
    }
    let ty = sy + 0.21;
    if sd_round_box(x, y, 0.0, ty, 0.085, 0.15, 0.075) <= 0.0 {
        c = ink;
        if detail && (x * x + (y - (ty + 0.05)).powi(2)).sqrt() <= 0.036 {
            c = white;
        }
    }

    [c[0], c[1], c[2], 1.0]
}
