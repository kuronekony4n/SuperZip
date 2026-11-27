//! Motion helpers: eased hover/appear transitions shared by every view.
//!
//! All helpers honour the global [`Motion`] level. `Off` snaps everything,
//! `Reduced` keeps fades but drops movement (see [`slide`]).

use std::sync::atomic::{AtomicU8, Ordering};

use eframe::egui::{self, emath::easing, Color32, Id};

use crate::settings::Motion;

static MOTION: AtomicU8 = AtomicU8::new(0);

/// Fast transitions: hover tints, icon colours.
pub const FAST: f32 = 0.12;
/// Default transitions: selection, dialog entrance.
pub const NORMAL: f32 = 0.18;
/// Slow transitions: page entrance, theme crossfade.
pub const SLOW: f32 = 0.28;

pub fn set_motion(m: Motion) {
    // Respect the system-wide "Animation effects" switch.
    let m = if m == Motion::Full && !crate::platform::system_animations_enabled() {
        Motion::Reduced
    } else {
        m
    };
    let v = match m {
        Motion::Full => 0,
        Motion::Reduced => 1,
        Motion::Off => 2,
    };
    MOTION.store(v, Ordering::Relaxed);
}

pub fn motion() -> Motion {
    match MOTION.load(Ordering::Relaxed) {
        0 => Motion::Full,
        1 => Motion::Reduced,
        _ => Motion::Off,
    }
}

/// True when anything may animate at all.
pub fn enabled() -> bool {
    motion() != Motion::Off
}

/// True when elements may move (slides, lifts, staggers).
pub fn moves() -> bool {
    motion() == Motion::Full
}

/// Scale a duration by the motion level.
pub fn dur(base: f32) -> f32 {
    if enabled() {
        base
    } else {
        0.0
    }
}

/// Movement distance in pixels, zero unless motion is `Full`.
pub fn slide(px: f32) -> f32 {
    if moves() {
        px
    } else {
        0.0
    }
}

/// Eased 0→1 transition that follows a boolean (hover, selection, open).
pub fn hover_t(ctx: &egui::Context, id: Id, on: bool) -> f32 {
    hover_t_with(ctx, id, on, FAST)
}

pub fn hover_t_with(ctx: &egui::Context, id: Id, on: bool, time: f32) -> f32 {
    ctx.animate_bool_with_time_and_easing(id, on, dur(time), easing::cubic_out)
}

/// Smoothly follow a numeric target (sliding highlights, progress fill).
pub fn value_t(ctx: &egui::Context, id: Id, target: f32, time: f32) -> f32 {
    ctx.animate_value_with_time(id, target, dur(time))
}

/// Eased 0→1 progress since `id` was first shown. Restarts whenever the
/// element was absent for a frame, so re-opening replays the entrance.
pub fn appear_t(ctx: &egui::Context, id: Id, time: f32) -> f32 {
    appear_delayed(ctx, id, 0.0, time)
}

/// Like [`appear_t`] but starts after `delay` seconds (for staggers).
pub fn appear_delayed(ctx: &egui::Context, id: Id, delay: f32, time: f32) -> f32 {
    if !enabled() || time <= 0.0 {
        return 1.0;
    }
    let now = ctx.input(|i| i.time);
    let frame = ctx.cumulative_frame_nr();
    let start = ctx.data_mut(|d| {
        let entry = d.get_temp_mut_or_insert_with(id, || (now, frame));
        if entry.1 + 1 < frame {
            entry.0 = now;
        }
        entry.1 = frame;
        entry.0
    });
    let elapsed = (now - start) as f32 - delay;
    let raw = (elapsed / time).clamp(0.0, 1.0);
    if raw < 1.0 {
        ctx.request_repaint();
    }
    easing::cubic_out(raw)
}

/// Restart an [`appear_t`] animation from zero (e.g. on navigation).
pub fn restart(ctx: &egui::Context, id: Id) {
    let now = ctx.input(|i| i.time);
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(id, (now, frame)));
}

/// Seconds since start, for looping effects (shimmer, breathing borders).
/// Requests a repaint, so only call it while the effect is visible.
pub fn clock(ctx: &egui::Context) -> f32 {
    if !enabled() {
        return 0.0;
    }
    ctx.request_repaint();
    ctx.input(|i| i.time) as f32
}

/// Smooth 0→1→0 pulse with the given period in seconds.
pub fn pulse(ctx: &egui::Context, period: f32) -> f32 {
    if !enabled() {
        return 0.5;
    }
    let t = clock(ctx) / period * std::f32::consts::TAU;
    0.5 - 0.5 * t.cos()
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// Multiply a colour's opacity (premultiplied-safe).
pub fn with_alpha(c: Color32, f: f32) -> Color32 {
    c.gamma_multiply(f.clamp(0.0, 1.0))
}
