//! A window raised from under others surfaces through them (after the approved web prototype
//! «Всплытие окна», variant «Целиком»): it stays where it was in the stack, and a second
//! picture of it, on top, shows only inside its own shape swelling out of the middle of the
//! part of it that was covered (the bounding box of what the windows above hid of it; the
//! part already in sight is left alone). Along that front a band of clear glass bends its
//! content toward the front; the band narrows to nothing as the front reaches that part's
//! edges, so no rim is ever left. Its shadow falls only on that part (and on past the
//! window's edges it shares). One way only: nothing pops or settles back once the window
//! shows whole.
//!
//! GPU path (gpu/mod.rs, render.rs `gpu_items`): the old order, then `Front` and the window's
//! frame and surfaces again, clipped to `front`, then the glass band. The CPU path raises at
//! once.
use crate::desk::Desk;
use crate::geom::Rect;
use crate::state::{Tile, WKey};

/// The prototype's: 410 ms, a glass band 48 px wide.
const DUR: f32 = 0.41;
const RIM: f32 = 48.0;

pub struct Surfacing {
    pub wk: WKey,
    /// The stack before the raise: the window is drawn at its old place there meanwhile.
    pub before: Vec<WKey>,
    /// What was covered of it (its frame's own coordinates: from its top left corner).
    area: Rect,
    t: f32,
}

/// The window's own shape swelling out of its middle (cubic-bezier(.3, 0, .25, 1)), and the
/// glass coming in over the first quarter.
fn body(e: f32) -> f32 {
    crate::winanim::bez([0.3, 0.0, 0.25, 1.0], e)
}
fn glass_in(e: f32) -> f32 {
    crate::winanim::bez([0.3, 0.0, 0.3, 1.0], (e / 0.25).min(1.0))
}

fn visible(d: &Desk, k: WKey) -> bool {
    d.windows.get(k).is_some_and(|w| w.workspace == d.workspace && !w.minimized && !w.desktop() && !w.toast && d.surfaces.get(w.surf).is_some_and(|s| s.mapped))
}

/// Called before `wk` is raised: it surfaces if a window above it covers part of it.
pub fn start(d: &mut Desk, wk: WKey) {
    finish(d);
    let Some(w) = d.windows.get(wk) else { return };
    if w.desktop() || w.toast || w.morph.is_some() || w.tile == Tile::Fullscreen || !visible(d, wk) {
        return;
    }
    let Some(f) = crate::wm::frame_rect(d, wk) else { return };
    let Some(at) = d.stack.iter().position(|k| *k == wk) else { return };
    let covered = d.stack[at + 1..]
        .iter()
        .filter(|k| visible(d, **k))
        .filter_map(|k| crate::wm::frame_rect(d, *k))
        .map(|o| o.intersect(&f))
        .filter(|r| !r.is_empty())
        .fold(None, |a: Option<Rect>, r| Some(a.map_or(r, |a| a.union(&r))));
    let Some(area) = covered else { return };
    d.overlay.surfacing = Some(Surfacing { wk, before: d.stack.clone(), area: area.translate(-f.x, -f.y), t: 0.0 });
    d.overlay.animating = true;
}

/// Ends it at once (another raise, the window gone).
pub fn finish(d: &mut Desk) {
    if let Some(s) = d.overlay.surfacing.take() {
        if d.windows.contains(s.wk) {
            crate::wm::damage_window(d, s.wk);
        }
    }
}

/// The window surfacing now and where it is in its time (0..1).
pub fn now(d: &Desk) -> Option<(WKey, f32)> {
    let s = d.overlay.surfacing.as_ref()?;
    d.windows.contains(s.wk).then(|| (s.wk, (s.t / DUR).clamp(0.0, 1.0)))
}

/// The order windows are drawn in while it surfaces: the stack before the raise (windows
/// that came since keep theirs, after).
pub fn order(d: &Desk, v: &mut [WKey]) {
    if let Some(s) = &d.overlay.surfacing {
        v.sort_by_key(|k| s.before.iter().position(|b| b == k).unwrap_or(usize::MAX));
    }
}

/// Where the surfacing is now (logical): the window, its front (its frame scaled about its
/// middle, inside the frame) and the front's corners; the glass band along the front, the
/// ripple ahead of it over what still covers the window (widths, px; 0: none), and how much
/// of its shadow it casts (0..1).
#[derive(Clone, Copy, Debug)]
pub struct Front {
    pub wk: WKey,
    pub rect: Rect,
    pub radius: i32,
    pub band: f32,
    pub ripple: f32,
    pub shadow: f32,
    /// The band's bend and the ripple's (px), and the glass's strength (0..1).
    pub bend: f32,
    pub ripple_bend: f32,
    pub glass: f32,
    /// Where its shadow may fall (logical): the covered part, on past the window's edges it
    /// shares. None: anywhere (the whole window was covered).
    pub shadow_clip: Option<Rect>,
}

/// The prototype's bends: 40 px at the front, 16 px in the ripple.
const BEND: f32 = 40.0;
const RIPPLE_BEND: f32 = 16.0;

/// The ripple's band ahead of the front, px (the prototype's: 16 px of bend).
const RIPPLE: f32 = 36.0;

fn shadow_in(e: f32) -> f32 {
    crate::winanim::bez([0.3, 0.0, 0.3, 1.0], (e / 0.8).min(1.0))
}

/// How far past the window's edges the shadow may fall (logical px): past its reach.
const SHADOW_OUT: i32 = 256;

pub fn front(d: &Desk) -> Option<Front> {
    let (wk, e) = now(d)?;
    let f = crate::wm::frame_rect(d, wk)?;
    let rad = crate::shell::window_radius(d, wk).max(1);
    // The covered part, where the window is now.
    let a = d.overlay.surfacing.as_ref()?.area.translate(f.x, f.y).intersect(&f);
    let a = if a.is_empty() { f } else { a };
    let shadow_clip = (a != f).then(|| {
        let out = |edge: i32, of: i32, by: i32| if edge == of { edge + by } else { edge };
        Rect::from_edges(out(a.x, f.x, -SHADOW_OUT), out(a.y, f.y, -SHADOW_OUT), out(a.x1(), f.x1(), SHADOW_OUT), out(a.y1(), f.y1(), SHADOW_OUT))
    });
    let side = a.w.min(a.h) as f32;
    // The whole window: on past its edges by the band's width, so it leaves the window as it
    // ends. A part: up to that part's edges and no further (the rest is in sight already; a
    // see-through window's picture twice over it would show lighter).
    let k = if a == f { body(e) * (1.0 + 2.0 * RIM / side.max(1.0)) } else { body(e) };
    let (cx, cy) = (a.x as f32 + a.w as f32 / 2.0, a.y as f32 + a.h as f32 / 2.0);
    let (hw, hh) = (a.w as f32 * k / 2.0, a.h as f32 * k / 2.0);
    let r = Rect::from_edges((cx - hw).floor() as i32, (cy - hh).floor() as i32, (cx + hw).ceil() as i32, (cy + hh).ceil() as i32).intersect(&a);
    // The gap left to the nearest edge: the band narrows to nothing as the front gets there.
    let gap = ((1.0 - k) * side / 2.0).max(0.0);
    let band = RIM.min(gap) * glass_in(e);
    let rr = rad.min(r.w.min(r.h) / 2).max(1);
    let ripple = RIPPLE.min(gap) * glass_in(e);
    let g = glass_in(e);
    Some(Front { wk, rect: r, radius: rr, band, ripple, shadow: shadow_in(e), bend: BEND * g, ripple_bend: RIPPLE_BEND * g, glass: g, shadow_clip })
}

/// Advances it by `dt` seconds; true while it moves.
pub fn tick(d: &mut Desk, dt: f32) -> bool {
    let Some(s) = d.overlay.surfacing.as_mut() else { return false };
    s.t += dt;
    let (wk, done) = (s.wk, s.t >= DUR);
    if !d.windows.contains(wk) {
        d.overlay.surfacing = None;
        return false;
    }
    if let Some(r) = crate::render::frame_extent(d, wk) {
        d.damage(r);
    }
    if done {
        finish(d);
    }
    !done
}
