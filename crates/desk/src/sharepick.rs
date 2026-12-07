//! What to share, picked on the screen itself: xdg-desktop-portal-wlr runs `resc-desk
//! share-pick` as its chooser (dmenu style: the monitors and windows it can share on stdin,
//! the one picked on stdout). That asks the desk, which dims every monitor and lets the
//! pointer pick: what is under it shows clear and outlined — a window (when windows may be
//! shared), else the monitor — a click takes it; a pill at the top of each monitor says so
//! and, with more than one monitor, offers «Все мониторы» (every monitor as one picture,
//! capture.rs). Esc or a right click declines. The live screens stay live meanwhile.
use crate::desk::Desk;
use crate::font;
use crate::geom::Rect;
use crate::render::{argb, Canvas, Xf};
use crate::state::WKey;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Monitor(usize),
    Window(WKey),
    All,
}

pub struct Pick {
    /// Windows may be picked (the program asked for them too).
    windows: bool,
    /// «Все мониторы» is on offer.
    all: bool,
    hover: Option<Target>,
}

#[derive(Default)]
pub struct State {
    pub pick: Option<Pick>,
    /// The answer for the chooser, once given: Some(None) declined.
    pub result: Option<Option<Target>>,
}

pub fn active(d: &Desk) -> bool {
    d.share.pick.is_some()
}

const PILL_H: i32 = 44;
const BTN_W: i32 = 150;

/// The pill on output `oi` (logical) and its «Все мониторы» button.
fn pill(d: &Desk, oi: usize) -> (Rect, Option<Rect>) {
    let o = d.outputs[oi].rect();
    let all = d.share.pick.as_ref().is_some_and(|p| p.all);
    let text_w = font::text_width(text(d), 15.0);
    let w = (text_w + 40 + if all { BTN_W + 12 } else { 0 }).min(o.w - 24);
    let r = Rect::new(o.x + (o.w - w) / 2, o.y + 24, w, PILL_H);
    let btn = all.then(|| Rect::new(r.x1() - BTN_W - 6, r.y + 6, BTN_W, PILL_H - 12));
    (r, btn)
}

/// What the pill says: windows only when the program may share one.
fn text(d: &Desk) -> &'static str {
    if d.share.pick.as_ref().is_some_and(|p| p.windows) {
        "Что показать? Щёлкните монитор или окно · Esc — отмена"
    } else {
        "Какой монитор показать? Щёлкните его · Esc — отмена"
    }
}

/// `ctl share-pick begin [windows] [all]`: the picking starts (again, if it was on).
pub fn begin(d: &mut Desk, windows: bool, all: bool) {
    let all = all && d.outputs.len() > 1;
    d.share.pick = Some(Pick { windows, all, hover: None });
    d.share.result = None;
    let (x, y) = (d.seat.x, d.seat.y);
    hover(d, x, y);
    d.damage_all();
    crate::input::damage_cursor(d);
}

fn end(d: &mut Desk, t: Option<Target>) {
    d.share.pick = None;
    d.share.result = Some(t);
    d.damage_all();
    crate::input::damage_cursor(d);
}

/// What the pointer at (x, y) would pick.
fn target_at(d: &Desk, x: f64, y: f64) -> Option<Target> {
    let p = d.share.pick.as_ref()?;
    let oi = d.output_at(x, y)?;
    let (_, btn) = pill(d, oi);
    if btn.is_some_and(|b| b.contains(x, y)) {
        return Some(Target::All);
    }
    if p.windows {
        if let Some((wk, _)) = crate::wm::hit_test(d, x, y).filter(|(wk, _)| !d.windows[*wk].desktop() && !d.windows[*wk].toast) {
            return Some(Target::Window(wk));
        }
    }
    Some(Target::Monitor(oi))
}

/// Where a target is (logical).
fn target_rect(d: &Desk, t: Target) -> Option<Rect> {
    match t {
        Target::Monitor(oi) => d.outputs.get(oi).map(|o| o.rect()),
        Target::Window(wk) => crate::wm::frame_rect(d, wk),
        Target::All => d.outputs.iter().map(|o| o.rect()).reduce(|a, b| a.union(&b)),
    }
}

pub fn hover(d: &mut Desk, x: f64, y: f64) {
    if !active(d) {
        return;
    }
    let new = target_at(d, x, y);
    let old = d.share.pick.as_ref().and_then(|p| p.hover);
    if new != old {
        let rs: Vec<Rect> = [old, new].into_iter().flatten().filter_map(|t| target_rect(d, t)).collect();
        for r in rs {
            d.damage(r.inflate(6));
        }
        // The pills (the button lights up).
        for oi in 0..d.outputs.len() {
            let (r, _) = pill(d, oi);
            d.damage(r.inflate(2));
        }
        if let Some(p) = d.share.pick.as_mut() {
            p.hover = new;
        }
    }
}

/// A press while picking (true: taken): left picks, others decline.
pub fn press(d: &mut Desk, button: u32) -> bool {
    if !active(d) {
        return false;
    }
    if button == crate::input::BTN_LEFT {
        let t = target_at(d, d.seat.x, d.seat.y);
        end(d, t);
    } else {
        end(d, None);
    }
    true
}

/// Keys while picking: Esc declines, the rest is swallowed.
pub fn key(d: &mut Desk, code: u32, pressed: bool) -> bool {
    if !active(d) || !pressed {
        return false;
    }
    if code == crate::input::key::ESC {
        end(d, None);
    }
    true
}

/// `ctl share-pick poll`: the answer, once there (taken: given once).
pub fn poll(d: &mut Desk) -> String {
    match d.share.result.take() {
        None if active(d) => "wait".into(),
        None => "none".into(),
        Some(None) => "cancel".into(),
        Some(Some(Target::Monitor(oi))) => match d.outputs.get(oi) {
            Some(o) => format!("monitor {}", o.name),
            None => "cancel".into(),
        },
        Some(Some(Target::Window(wk))) => format!("window {}", crate::capture::identifier(Some(wk))),
        Some(Some(Target::All)) => format!("window {}", crate::capture::identifier(None)),
    }
}

/// Over everything on output `oi`: the dim, what would be picked clear and outlined, the pill.
pub fn draw(d: &Desk, oi: usize, xf: Xf, cv: &mut Canvas, clip: Rect) {
    let Some(p) = d.share.pick.as_ref() else { return };
    let o = d.outputs[oi].rect();
    let dim = argb(120, 0, 0, 0);
    let hr = p.hover.and_then(|t| target_rect(d, t)).map(|r| r.intersect(&o)).filter(|r| !r.is_empty());
    match hr {
        None => cv.fill(clip, xf.r(o), dim),
        Some(a) => {
            for r in [
                Rect::from_edges(o.x, o.y, o.x1(), a.y),
                Rect::from_edges(o.x, a.y1(), o.x1(), o.y1()),
                Rect::from_edges(o.x, a.y, a.x, a.y1()),
                Rect::from_edges(a.x1(), a.y, o.x1(), a.y1()),
            ] {
                if !r.is_empty() {
                    cv.fill(clip, xf.r(r), dim);
                }
            }
            let pa = xf.r(a);
            let t = (3.0 * xf.scale).round().max(2.0) as i32;
            let line = crate::look::accent();
            for r in [
                Rect::new(pa.x, pa.y, pa.w, t),
                Rect::new(pa.x, pa.y1() - t, pa.w, t),
                Rect::new(pa.x, pa.y + t, t, pa.h - 2 * t),
                Rect::new(pa.x1() - t, pa.y + t, t, pa.h - 2 * t),
            ] {
                cv.fill(clip, r, line);
            }
        }
    }
    // The pill: what to do, and «Все мониторы».
    let (r, btn) = pill(d, oi);
    let s = xf.scale;
    cv.rrect(clip, xf.r(r), (PILL_H as f64 / 2.0 * s) as i32, argb(235, 24, 24, 30));
    let text_max = r.w - 40 - btn.map_or(0, |b| b.w + 12);
    font::draw_text(cv, clip, xf, r.x + 20, r.y + PILL_H / 2 + 5, text(d), 15.0, 0xffff_ffff, text_max);
    if let Some(b) = btn {
        let on = p.hover == Some(Target::All);
        let c = if on { crate::look::accent() } else { argb(255, 60, 60, 72) };
        cv.rrect(clip, xf.r(b), ((b.h as f64) / 2.0 * s) as i32, c);
        let label = crate::capture::ALL_TITLE;
        let tw = font::text_width_w(label, 14.0, font::W::Semi);
        font::draw_text_w(cv, clip, xf, b.x + (b.w - tw) / 2, b.y + b.h / 2 + 5, label, 14.0, 0xffff_ffff, b.w - 8, font::W::Semi);
    }
}

// ------------------------------------------------------------------ the chooser

/// `resc-desk share-pick`: xdg-desktop-portal-wlr's chooser (dmenu style). Reads the
/// choices, has the desk show the picker, prints the line picked; nothing when declined.
pub fn cli() -> i32 {
    use std::io::BufRead;
    let lines: Vec<String> = std::io::stdin().lock().lines().map_while(Result::ok).map(|l| l.trim_end().to_string()).filter(|l| !l.is_empty()).collect();
    // The desk this portal serves: by its Wayland display.
    if std::env::var("RESC_DESK_CTL").is_err() {
        if let (Ok(rt), Ok(wd)) = (std::env::var("XDG_RUNTIME_DIR"), std::env::var("WAYLAND_DISPLAY")) {
            let p = format!("{rt}/resc-desk-{wd}.ctl");
            if std::path::Path::new(&p).exists() {
                std::env::set_var("RESC_DESK_CTL", p);
            }
        }
    }
    let windows = lines.iter().any(|l| l.starts_with("Window: ") && !l.ends_with(&format!("({})", crate::capture::identifier(None))));
    let all = lines.iter().any(|l| l.ends_with(&format!("({})", crate::capture::identifier(None))) || *l == format!("Window: {}", crate::capture::identifier(None)));
    let mut cmd = String::from("share-pick begin");
    if windows {
        cmd.push_str(" windows");
    }
    if all {
        cmd.push_str(" all");
    }
    if let Err(e) = crate::ipc::request(&cmd) {
        eprintln!("share-pick: {e}");
        // No desk to ask: the first monitor, as without a chooser.
        if let Some(l) = lines.iter().find(|l| l.starts_with("Monitor: ")) {
            println!("{l}");
        }
        return 0;
    }
    let start = std::time::Instant::now();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(40));
        let ans = match crate::ipc::request("share-pick poll") {
            Ok(a) => a.trim().to_string(),
            Err(_) => return 1,
        };
        if ans == "wait" {
            if start.elapsed().as_secs() > 300 {
                let _ = crate::ipc::request("share-pick cancel");
                return 1;
            }
            continue;
        }
        let line = if let Some(name) = ans.strip_prefix("monitor ") {
            let want = format!("Monitor: {name}");
            lines.iter().find(|l| **l == want || l.starts_with(&format!("{want} ")))
        } else if let Some(id) = ans.strip_prefix("window ") {
            lines.iter().find(|l| l.ends_with(&format!("({id})")) || **l == format!("Window: {id}"))
        } else {
            None
        };
        if let Some(l) = line {
            println!("{l}");
        }
        return 0;
    }
}

/// `ctl share-pick ...`.
pub fn ctl(d: &mut Desk, rest: &[&str], out: &mut String) -> Result<(), String> {
    match rest.first().copied() {
        Some("begin") => {
            begin(d, rest.contains(&"windows"), rest.contains(&"all"));
        }
        Some("poll") => {
            out.push_str(&poll(d));
            out.push('\n');
        }
        Some("cancel") => {
            if active(d) {
                end(d, None);
            }
            d.share.result = None;
        }
        _ => return Err("share-pick begin [windows] [all] | poll | cancel".into()),
    }
    Ok(())
}
