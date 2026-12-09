//! PHYSICAL MONITOR LAYOUT. Every output is a rectangle on one flat plane in
//! millimetres (left, top, width, height; top downward). The desktop's logical
//! coordinates ARE that plane, scaled by one factor `k` (logical px per mm):
//!
//!   logical = (mm - origin) * k,   output scale = device px / (plane width * k)
//!
//! so one logical unit is the same physical size on every monitor. A window keeps
//! its physical size and height when it crosses a joint, a window spanning two
//! monitors runs on straight across the bezel (the part behind the bezel is simply
//! not shown), and the pointer crosses at the physical height it left at.
//!
//! The plane comes from (in order): the saved calibration (~/.config/resc-desk/
//! displays.conf), LittleBigMouse's Current.xml (same idea as RESC's F11 cover
//! mode, crates/resc_window/src/physical.rs), the monitor's reported size (EDID),
//! or 96 dpi × the scale hint.
use crate::desk::Desk;
use crate::geom::Rect;
use std::collections::HashMap;

#[derive(Default)]
pub struct DisplayConfig {
    pub ui_scale: f64,
    pub planes: HashMap<String, [f64; 4]>,
    /// "Склеить по горизонтали": horizontal bezel gaps collapse (nothing hides behind
    /// a bezel); heights and physical scale stay as calibrated.
    pub glue: bool,
    pub wallpaper: Option<String>,
    /// Monitors' own pictures: output name → path (wallpaper.rs).
    pub wallpapers: std::collections::BTreeMap<String, String>,
    /// Live wallpaper «Частицы» (livewall.rs), its trails fading toward the picture.
    pub wallpaper_live: bool,
    pub wallpaper_live_picture: bool,
    /// Settings: frosted or clear glass, and the frost's sigma (CSS px).
    pub glass_frosted: bool,
    pub glass_blur: f32,
    /// The bezel's width (CSS px).
    pub glass_bezel: f32,
    pub glass_win_bezel: f32,
    /// How programs start and windows close (life.rs): 0 «из кнопки», 1 «из значка»;
    /// 0 into the button, 1 evaporates, 2 into the ✕.
    pub anim_launch: u8,
    pub anim_close: u8,
    /// Each monitor's own settings (monitors.rs), the main one and Win+P's way.
    pub mons: HashMap<String, crate::monitors::MonCfg>,
    pub primary: Option<String>,
    pub project: crate::monitors::Project,
    /// The taskbar on every monitor (true) or on the main one only.
    pub taskbar_all: bool,
    /// The taskbar slides away and comes back at the screen's bottom edge (Windows' «Автоматически скрывать»).
    pub taskbar_autohide: bool,
    /// With autohide: it stays out on an empty desktop (no window on that monitor).
    pub taskbar_keep_desktop: bool,
    /// The system's sounds (chime.rs): start-up and notifications.
    pub sounds: bool,
    /// Every animation ten times slower (to look at them frame by frame).
    pub anim_slow: bool,
    /// No animations: everything shows at once (the least work for the CPU and GPU).
    pub anim_off: bool,
    /// The user's own passages between monitors («шлейфы», Параметры → Мониторы).
    pub links: Vec<Link>,
}

/// An edge of a monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

    pub fn key(self) -> &'static str {
        match self {
            Side::Left => "left",
            Side::Right => "right",
            Side::Top => "top",
            Side::Bottom => "bottom",
        }
    }

    pub fn from_key(k: &str) -> Option<Side> {
        Side::ALL.into_iter().find(|s| s.key() == k)
    }

    pub fn opposite(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
        }
    }

    /// Left or right: the pointer crosses it moving sideways.
    pub fn vertical(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

/// A passage («шлейф»): the pointer leaving monitor `a` through its `side` comes out on
/// monitor `b` through the opposite edge, and back the same way — wherever the two stand,
/// across any gap and past any wall. Where another monitor touches that edge, it still
/// goes there.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub a: String,
    pub side: Side,
    pub b: String,
}

impl Link {
    /// The same passage seen from either end.
    pub fn same(&self, o: &Link) -> bool {
        (self.a == o.a && self.side == o.side && self.b == o.b) || (self.a == o.b && self.side == o.side.opposite() && self.b == o.a)
    }
}

/// Adds a passage (none twice; none from a monitor to itself).
pub fn add_link(c: &mut DisplayConfig, l: Link) -> bool {
    if l.a == l.b || c.links.iter().any(|o| o.same(&l)) {
        return false;
    }
    c.links.push(l);
    true
}

/// Calibration mode state (Параметры → Мониторы → Калибровка).
pub struct Calib {
    pub sel: usize,
    pub backup: Vec<[f64; 4]>,
    pub note: String,
}

fn config_path() -> String {
    let base = std::env::var("XDG_CONFIG_HOME")
        .unwrap_or_else(|_| format!("{}/.config", std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())));
    format!("{base}/resc-desk/displays.conf")
}

pub fn load_config() -> DisplayConfig {
    let mut c = DisplayConfig {
        ui_scale: 1.0,
        planes: HashMap::new(),
        glue: false,
        wallpaper: None,
        wallpapers: Default::default(),
        wallpaper_live: false,
        wallpaper_live_picture: false,
        glass_frosted: true,
        glass_blur: crate::glass::FROST,
        glass_bezel: crate::glass::BEZEL,
        glass_win_bezel: crate::glass::WIN_BEZEL,
        anim_launch: 0,
        anim_close: 0,
        mons: HashMap::new(),
        primary: None,
        project: Default::default(),
        taskbar_all: true,
        taskbar_autohide: false,
        taskbar_keep_desktop: true,
        sounds: true,
        anim_slow: false,
        anim_off: false,
        links: Vec::new(),
    };
    let Ok(text) = std::fs::read_to_string(config_path()) else { return c };
    for line in text.lines() {
        if let Some((o, p)) = line.strip_prefix("wallpaper_on ").and_then(|r| r.split_once(' ')) {
            c.wallpapers.insert(o.to_string(), p.trim().to_string());
            continue;
        }
        if let Some(p) = line.strip_prefix("wallpaper ") {
            c.wallpaper = Some(p.trim().to_string());
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        match f.as_slice() {
            ["ui_scale", v] => c.ui_scale = v.parse().unwrap_or(1.0f64).clamp(0.5, 4.0),
            ["wallpaper_live", v] => {
                c.wallpaper_live = *v != "off";
                c.wallpaper_live_picture = *v == "picture";
            }
            ["glue", v] => c.glue = *v == "on",
            ["glass_frost", v] => c.glass_frosted = *v != "off",
            ["glass_win_bezel", v] => c.glass_win_bezel = v.parse().unwrap_or(crate::glass::WIN_BEZEL).clamp(0.0, crate::glass::MAX_BEZEL),
            ["glass_bezel", v] => c.glass_bezel = v.parse().unwrap_or(crate::glass::BEZEL).clamp(0.0, crate::glass::MAX_BEZEL),
            ["anim_launch", v] => c.anim_launch = v.parse::<u8>().unwrap_or(0).min(1),
            ["anim_close", v] => c.anim_close = v.parse::<u8>().unwrap_or(0).min(2),
            ["monitor", name, rest @ ..] => {
                c.mons.insert(name.to_string(), crate::monitors::MonCfg::parse(rest));
            }
            ["primary", name] => c.primary = Some(name.to_string()),
            ["link", a, side, b] => {
                if let Some(side) = Side::from_key(side) {
                    add_link(&mut c, Link { a: a.to_string(), side, b: b.to_string() });
                }
            }
            ["taskbar", v] => c.taskbar_all = *v != "main",
            ["taskbar_autohide", v] => c.taskbar_autohide = *v == "on",
            ["taskbar_keep_desktop", v] => c.taskbar_keep_desktop = *v == "on",
            ["sounds", v] => c.sounds = *v != "off",
            ["anim_slow", v] => c.anim_slow = *v == "on",
            ["anim_off", v] => c.anim_off = *v == "on",
            ["project", p] => c.project = crate::monitors::Project::from_key(p).unwrap_or_default(),
            ["glass_blur", v] => c.glass_blur = v.parse().unwrap_or(crate::glass::FROST).clamp(0.0, crate::glass::MAX_BLUR),
            // A glass place's dim, blur and edge (look.rs).
            // One app's window (look.rs AppWin): APP_ID on|off RADIUS.
            ["glass_window", id, on, radius] => {
                if let Ok(radius) = radius.parse() {
                    crate::look::set_app_win(id, Some(crate::look::AppWin { on: *on == "on", radius }));
                }
            }
            ["glass_place", k, dim, blur, bezel] => {
                if let (Ok(dim), Ok(blur), Ok(bezel)) = (dim.parse(), blur.parse(), bezel.parse()) {
                    crate::look::set_glass_key(k, crate::look::Glass { dim, blur, bezel });
                }
            }
            ["output", name, x, y, w, h] => {
                let v: Vec<f64> = [x, y, w, h].iter().filter_map(|s| s.parse().ok()).collect();
                if v.len() == 4 && v[2] > 0.0 && v[3] > 0.0 {
                    c.planes.insert(name.to_string(), [v[0], v[1], v[2], v[3]]);
                }
            }
            _ => {}
        }
    }
    c
}

pub fn save_config(d: &Desk) -> std::io::Result<String> {
    let path = config_path();
    if let Some(dir) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut s = String::from("# resc-desk physical monitor layout, millimetres: output NAME left top width height\n");
    s.push_str(&format!("ui_scale {}\n", d.display_cfg.ui_scale));
    s.push_str(&format!("glue {}\n", if d.display_cfg.glue { "on" } else { "off" }));
    if let Some(w) = &d.display_cfg.wallpaper {
        s.push_str(&format!("wallpaper {w}\n"));
    }
    for (o, w) in &d.display_cfg.wallpapers {
        s.push_str(&format!("wallpaper_on {o} {w}\n"));
    }
    if d.display_cfg.wallpaper_live {
        s.push_str(&format!("wallpaper_live {}\n", if d.display_cfg.wallpaper_live_picture { "picture" } else { "particles" }));
    }
    s.push_str(&format!("glass_frost {}\n", if d.display_cfg.glass_frosted { "on" } else { "off" }));
    s.push_str(&format!("glass_blur {}\n", d.display_cfg.glass_blur));
    s.push_str(&format!("glass_bezel {}\n", d.display_cfg.glass_bezel));
    s.push_str(&format!("glass_win_bezel {}\n", d.display_cfg.glass_win_bezel));
    for p in crate::look::PLACES {
        let g = crate::look::glass(p);
        s.push_str(&format!("glass_place {} {} {} {}\n", p.key(), g.dim, g.blur, g.bezel));
    }
    for (a, g) in crate::look::app_glasses() {
        s.push_str(&format!("glass_place app:{a} {} {} {}\n", g.dim, g.blur, g.bezel));
    }
    for (a, w) in crate::look::app_wins() {
        s.push_str(&format!("glass_window {a} {} {}\n", if w.on { "on" } else { "off" }, w.radius));
    }
    s.push_str(&format!("anim_launch {}\n", d.display_cfg.anim_launch));
    s.push_str(&format!("anim_close {}\n", d.display_cfg.anim_close));
    if let Some(p) = &d.display_cfg.primary {
        s.push_str(&format!("primary {p}\n"));
    }
    s.push_str(&format!("project {}\n", d.display_cfg.project.key()));
    s.push_str(&format!("taskbar {}\n", if d.display_cfg.taskbar_all { "all" } else { "main" }));
    s.push_str(&format!("taskbar_autohide {}\n", if d.display_cfg.taskbar_autohide { "on" } else { "off" }));
    s.push_str(&format!("sounds {}\n", if d.display_cfg.sounds { "on" } else { "off" }));
    s.push_str(&format!("anim_slow {}\n", if d.display_cfg.anim_slow { "on" } else { "off" }));
    s.push_str(&format!("anim_off {}\n", if d.display_cfg.anim_off { "on" } else { "off" }));
    s.push_str(&format!("taskbar_keep_desktop {}\n", if d.display_cfg.taskbar_keep_desktop { "on" } else { "off" }));
    for l in &d.display_cfg.links {
        s.push_str(&format!("link {} {} {}\n", l.a, l.side.key(), l.b));
    }
    let mut mons: Vec<_> = d.display_cfg.mons.iter().collect();
    mons.sort_by(|a, b| a.0.cmp(b.0));
    for (n, c) in mons {
        s.push_str(&c.to_line(n));
        s.push('\n');
    }
    // Keep entries of monitors that are not connected right now.
    let mut all = d.display_cfg.planes.clone();
    for o in &d.outputs {
        all.insert(o.name.clone(), o.plane);
    }
    let mut names: Vec<_> = all.keys().cloned().collect();
    names.sort();
    for n in names {
        let p = all[&n];
        s.push_str(&format!("output {n} {:.2} {:.2} {:.2} {:.2}\n", p[0], p[1], p[2], p[3]));
    }
    std::fs::write(&path, s)?;
    Ok(path)
}

/// Initial plane for a new output: saved → reported mm → 96 dpi × hint; placed
/// to the right of the others, top-aligned with the first one.
pub fn initial_plane(d: &Desk, name: &str, pw: i32, ph: i32, mm: Option<(f64, f64)>, scale_hint: f64, pos: Option<(f64, f64)>) -> [f64; 4] {
    if let Some(p) = d.display_cfg.planes.get(name) {
        return *p;
    }
    let (w, h) = mm.filter(|m| m.0 > 1.0 && m.1 > 1.0).unwrap_or_else(|| {
        let mmpp = 25.4 / 96.0 * scale_hint.max(0.25);
        (pw as f64 * mmpp, ph as f64 * mmpp)
    });
    let (x, y) = pos.unwrap_or_else(|| {
        let right = d.outputs.iter().map(|o| o.plane[0] + o.plane[2]).fold(f64::MIN, f64::max);
        let top = d.outputs.first().map_or(0.0, |o| o.plane[1]);
        (if right == f64::MIN { 0.0 } else { right }, top)
    });
    [x, y, w, h]
}

/// Recomputes every output's logical position and scale from the plane.
/// The main monitor is the reference: its scale is `ui_scale` and it sits at (0,0).
pub fn relayout(d: &mut Desk) {
    let main = crate::monitors::primary_index(d);
    let Some(p0) = d.outputs.get(main).map(|o| (o.plane, o.pw)) else { return };
    let main_was = (d.outputs[main].x, d.outputs[main].y);
    let (plane0, pw0) = p0;
    // Glue: shift every monitor left by the horizontal gaps before it.
    let shifts = glue_shifts(&d.outputs.iter().map(|o| o.plane).collect::<Vec<_>>(), d.display_cfg.glue);
    for (o, s) in d.outputs.iter_mut().zip(&shifts) {
        o.shift_mm = *s;
    }
    let k = (pw0 as f64 / plane0[2]) / d.display_cfg.ui_scale.max(0.25);
    d.mm_k = k;
    d.mm_origin = (plane0[0] - shifts[main], plane0[1]);
    let ox = d.mm_origin.0;
    let mut changed = Vec::new();
    for (i, o) in d.outputs.iter_mut().enumerate() {
        let x = ((o.plane[0] - o.shift_mm - ox) * k).round() as i32;
        let y = ((o.plane[1] - plane0[1]) * k).round() as i32;
        let scale = o.pw as f64 / (o.plane[2] * k);
        if x != o.x || y != o.y || (scale - o.scale).abs() > 1e-9 {
            o.x = x;
            o.y = y;
            o.scale = scale;
            changed.push(i);
        }
    }
    if d.display_cfg.glue {
        let rects: Vec<_> = d.outputs.iter().map(|o| o.rect()).collect();
        for (i, o) in d.outputs.iter_mut().enumerate() {
            if let Some(r) = rects.iter().enumerate().find(|(j, r)| *j != i && (r.x1() - o.x).abs() <= 2 && r.x1() != o.x).map(|(_, r)| r) {
                o.x = r.x1();
                if !changed.contains(&i) {
                    changed.push(i);
                }
            }
        }
    }
    // The layout's top-left at (0, 0): X programs' screen starts there (Xwayland's root
    // window has no negative side), so a monitor left of or above the main one would be
    // off it: the X pointer stops at the main monitor's edge, games clamp there.
    let (minx, miny) = (d.outputs.iter().map(|o| o.x).min().unwrap_or(0), d.outputs.iter().map(|o| o.y).min().unwrap_or(0));
    if minx != 0 || miny != 0 {
        for (i, o) in d.outputs.iter_mut().enumerate() {
            o.x -= minx;
            o.y -= miny;
            if !changed.contains(&i) {
                changed.push(i);
            }
        }
        d.mm_origin.0 += minx as f64 / k;
        d.mm_origin.1 += miny as f64 / k;
    }
    // The whole layout moved (it does when a monitor left of or above the main one comes
    // or goes): windows and the pointer go along, staying where they were on their monitors.
    let (dx, dy) = (d.outputs[main].x - main_was.0, d.outputs[main].y - main_was.1);
    if (dx, dy) != (0, 0) {
        let keys = d.windows.keys();
        for wk in keys {
            let w = &mut d.windows[wk];
            w.x += dx;
            w.y += dy;
            if !w.restore.is_empty() {
                w.restore = w.restore.translate(dx, dy);
            }
        }
        d.seat.x += dx as f64;
        d.seat.y += dy as f64;
    }
    d.wall.invalidate();
    if changed.is_empty() {
        return;
    }
    for i in changed {
        broadcast_output(d, i);
    }
    crate::wm::outputs_changed(d);
}

/// Horizontal shift (mm) per monitor that closes the horizontal gaps between the
/// monitors' x-extents (sweep left to right). Vertical placement is untouched.
pub fn glue_shifts(planes: &[[f64; 4]], glue: bool) -> Vec<f64> {
    let mut out = vec![0.0; planes.len()];
    if !glue {
        return out;
    }
    let mut order: Vec<usize> = (0..planes.len()).collect();
    order.sort_by(|a, b| planes[*a][0].partial_cmp(&planes[*b][0]).unwrap_or(std::cmp::Ordering::Equal));
    let mut right = f64::MIN;
    let mut shift = 0.0;
    for i in order {
        let p = planes[i];
        if right != f64::MIN && p[0] > right {
            shift += p[0] - right;
        }
        out[i] = shift;
        right = right.max(p[0] + p[2]);
    }
    out
}

/// Re-sends wl_output / xdg_output state of output `idx` to every client.
pub fn broadcast_output(d: &mut Desk, idx: usize) {
    let id = d.outputs[idx].id;
    for ck in d.clients.keys() {
        let objs: Vec<_> = d.clients[ck].outputs.iter().filter(|(i, _)| *i == id).map(|(_, o)| *o).collect();
        for obj in objs {
            crate::server::send_output_info(d, ck, obj, idx, false);
        }
    }
}

// ------------------------------------------------------------------ calibration

pub fn toggle_calibration(d: &mut Desk) {
    if d.calib.is_some() {
        finish_calibration(d, false);
        return;
    }
    crate::shell::close_menus(d);
    let sel = d.output_at(d.seat.x, d.seat.y).unwrap_or(0);
    d.calib = Some(Calib { sel, backup: d.outputs.iter().map(|o| o.plane).collect(), note: String::new() });
    d.damage_all();
}

pub fn finish_calibration(d: &mut Desk, save: bool) {
    let Some(c) = d.calib.take() else { return };
    if save {
        match save_config(d) {
            Ok(p) => eprintln!("displays: saved {p}"),
            Err(e) => eprintln!("displays: save failed: {e}"),
        }
        for o in &d.outputs {
            d.display_cfg.planes.insert(o.name.clone(), o.plane);
        }
    } else {
        for (o, p) in d.outputs.iter_mut().zip(c.backup) {
            o.plane = p;
        }
        relayout(d);
    }
    d.damage_all();
}

/// Keyboard while calibrating. Arrows move the selected monitor (0.5 mm, Shift: 5 mm),
/// +/- resize it about its centre keeping the pixel aspect, Tab selects, Enter saves.
pub fn calib_key(d: &mut Desk, code: u32) {
    use crate::input::key;
    let shift = d.seat.held & 1 != 0;
    let step = if shift { 5.0 } else { 0.5 };
    let Some(c) = d.calib.as_mut() else { return };
    let n = d.outputs.len();
    let sel = c.sel.min(n.saturating_sub(1));
    match code {
        key::ESC => return finish_calibration(d, false),
        key::ENTER => return finish_calibration(d, true),
        key::TAB => {
            c.sel = (sel + 1) % n.max(1);
        }
        key::LEFT | key::RIGHT | key::UP | key::DOWN => {
            let p = &mut d.outputs[sel].plane;
            match code {
                key::LEFT => p[0] -= step,
                key::RIGHT => p[0] += step,
                key::UP => p[1] -= step,
                _ => p[1] += step,
            }
        }
        12 | 13 | 74 | 78 => {
            // minus, equal(+), keypad minus, keypad plus
            let grow = code == 13 || code == 78;
            let o = &mut d.outputs[sel];
            let aspect = o.ph as f64 / o.pw as f64;
            let p = &mut o.plane;
            let nw = (p[2] + if grow { step } else { -step }).max(20.0);
            let nh = nw * aspect;
            p[0] -= (nw - p[2]) / 2.0;
            p[1] -= (nh - p[3]) / 2.0;
            p[2] = nw;
            p[3] = nh;
        }
        34 => {
            // G: glue horizontally on/off
            d.display_cfg.glue = !d.display_cfg.glue;
        }
        38 => {
            // L: import LittleBigMouse
            let path = "/mnt/c/ProgramData/Mgth/LittleBigMouse/Current.xml";
            let note = match std::fs::read_to_string(path) {
                Ok(xml) => match import_lbm(d, &xml) {
                    Ok(n) => format!("LittleBigMouse: {n} мониторов"),
                    Err(e) => format!("LittleBigMouse: {e}"),
                },
                Err(_) => "LittleBigMouse: файл не найден".into(),
            };
            if let Some(c) = d.calib.as_mut() {
                c.note = note;
            }
        }
        _ => return,
    }
    relayout(d);
    d.damage_all();
}

// ------------------------------------------------------------------ LittleBigMouse

/// Applies LittleBigMouse's measured layout. Every output must be matched (by its
/// pixel size, in order), otherwise nothing changes: half mm / half pixels would
/// be a plane of two scales.
pub fn import_lbm(d: &mut Desk, xml: &str) -> Result<usize, String> {
    let zones = lbm_zones(xml);
    if zones.is_empty() {
        return Err("в файле нет зон".into());
    }
    let mut used = vec![false; zones.len()];
    let mut pick = Vec::new();
    for o in &d.outputs {
        let i = zones
            .iter()
            .enumerate()
            .position(|(i, z)| !used[i] && z.0[2] == o.pw as i64 && z.0[3] == o.ph as i64)
            .ok_or_else(|| format!("нет зоны {}x{} для {}", o.pw, o.ph, o.name))?;
        used[i] = true;
        pick.push(i);
    }
    let pixels: Vec<[i64; 4]> = pick.iter().map(|i| zones[*i].0).collect();
    let mut planes: Vec<[f64; 4]> = pick.iter().map(|i| zones[*i].1).collect();
    square_planes(&pixels, &mut planes);
    for (o, p) in d.outputs.iter_mut().zip(planes) {
        o.plane = p;
    }
    relayout(d);
    d.damage_all();
    Ok(pick.len())
}

/// Each zone's pixel rectangle and physical one (mm), read by hand.
fn lbm_zones(xml: &str) -> Vec<([i64; 4], [f64; 4])> {
    xml.split("<Zone ")
        .skip(1)
        .filter_map(|zone| {
            let px = lbm_rect(zone, "<PixelsBounds>")?;
            let mm = lbm_rect(zone, "<PhysicalBounds>")?;
            Some((px.map(|v| v.round() as i64), mm))
        })
        .filter(|(px, mm)| px[2] > 0 && px[3] > 0 && mm[2] > 0.0 && mm[3] > 0.0)
        .collect()
}

fn lbm_rect(zone: &str, tag: &str) -> Option<[f64; 4]> {
    let at = zone.find(tag)? + tag.len();
    let start = at + zone[at..].find("<Rect ")?;
    let end = start + zone[start..].find('>')?;
    let r = &zone[start..end];
    let attr = |name: &str| -> Option<f64> {
        let key = format!(" {name}=\"");
        let from = r.find(&key)? + key.len();
        r[from..from + r[from..].find('"')?].parse().ok()
    };
    Some([attr("Left")?, attr("Top")?, attr("Width")?, attr("Height")?])
}

/// LittleBigMouse's two sizes are not both trustworthy; the size ALONG the joint
/// with the primary is (the mouse crossing proves it), the other comes from the
/// pixel aspect, the edge facing the primary held. Same rule as RESC physical.rs.
fn square_planes(pixels: &[[i64; 4]], planes: &mut [[f64; 4]]) {
    let Some(first) = planes.first().copied() else { return };
    let primary = pixels.iter().position(|r| r[0] == 0 && r[1] == 0).map_or(first, |i| planes[i]);
    let (cx, cy) = (primary[0] + primary[2] * 0.5, primary[1] + primary[3] * 0.5);
    for (r, plane) in pixels.iter().zip(planes.iter_mut()) {
        let aspect = r[2] as f64 / r[3].max(1) as f64;
        let [l, t, w, h] = *plane;
        let (dx, dy) = (l + w * 0.5 - cx, t + h * 0.5 - cy);
        *plane = if dx.abs() >= dy.abs() {
            let nw = h * aspect;
            [if dx < 0.0 { l + w - nw } else if dx > 0.0 { l } else { l + (w - nw) * 0.5 }, t, nw, h]
        } else {
            let nh = w / aspect;
            [l, if dy < 0.0 { t + h - nh } else { t }, w, nh]
        };
    }
}

// ------------------------------------------------------------------ pointer across joints

/// The pointer left every output into a bezel gap: carry it across the gap along
/// the direction of motion to the monitor on the other side, at the same physical
/// height (LittleBigMouse-style). None when nothing is there (then it is clamped).
pub fn cross_gap(d: &Desk, from: (f64, f64), to: (f64, f64)) -> Option<(f64, f64)> {
    let rects: Vec<Rect> = d.outputs.iter().map(|o| o.rect()).collect();
    cross_gap_in(&rects, from, to, None)
}

/// The passages between the monitors connected now, both ways: (from, its edge, to).
pub fn links_now(d: &Desk) -> Vec<(usize, Side, usize)> {
    let at = |n: &str| d.outputs.iter().position(|o| o.name == n && !o.rect().is_empty());
    let mut v = Vec::new();
    for l in &d.display_cfg.links {
        if let (Some(a), Some(b)) = (at(&l.a), at(&l.b)) {
            if a != b {
                v.push((a, l.side, b));
                v.push((b, l.side.opposite(), a));
            }
        }
    }
    v
}

/// Through a passage: the pointer left `c` through `side` at `exit` and ends `over` past
/// that edge; where it comes out on `t`. Along the edge it keeps its place where the two
/// face each other (clamped onto `t`), else it lands at the same fraction of the edge.
fn through_link(c: Rect, t: Rect, side: Side, exit: (f64, f64), over: f64) -> (f64, f64) {
    const EPS: f64 = 1e-3;
    let along = |c0: i32, c1: i32, t0: i32, t1: i32, v: f64| -> f64 {
        if c0 < t1 && t0 < c1 {
            v.clamp(t0 as f64, t1 as f64 - EPS)
        } else {
            let f = ((v - c0 as f64) / (c1 - c0).max(1) as f64).clamp(0.0, 1.0);
            (t0 as f64 + f * (t1 - t0) as f64).clamp(t0 as f64, t1 as f64 - EPS)
        }
    };
    let over = over.max(0.0);
    match side {
        Side::Right => ((t.x as f64 + over).min(t.x1() as f64 - EPS), along(c.y, c.y1(), t.y, t.y1(), exit.1)),
        Side::Left => ((t.x1() as f64 - EPS - over).max(t.x as f64), along(c.y, c.y1(), t.y, t.y1(), exit.1)),
        Side::Bottom => (along(c.x, c.x1(), t.x, t.x1(), exit.0), (t.y as f64 + over).min(t.y1() as f64 - EPS)),
        Side::Top => (along(c.x, c.x1(), t.x, t.x1(), exit.0), (t.y1() as f64 - EPS - over).max(t.y as f64)),
    }
}

/// Of the passages out of `cur` through `side`, the one for a pointer leaving at `exit`:
/// one facing it there first, else the nearest along the edge.
fn link_for(rects: &[Rect], links: &[(usize, Side, usize)], cur: usize, side: Side, exit: (f64, f64)) -> Option<usize> {
    let v = if side.vertical() { exit.1 } else { exit.0 };
    links
        .iter()
        .filter(|(a, s, b)| *a == cur && *s == side && *b < rects.len())
        .map(|(_, _, b)| *b)
        .min_by(|&p, &q| {
            let dist = |i: usize| {
                let r = rects[i];
                let (lo, hi) = if side.vertical() { (r.y as f64, r.y1() as f64) } else { (r.x as f64, r.x1() as f64) };
                if v < lo { lo - v } else if v >= hi { v - hi } else { 0.0 }
            };
            dist(p).total_cmp(&dist(q))
        })
}

fn output_in(rects: &[Rect], x: f64, y: f64) -> Option<usize> {
    rects.iter().position(|r| r.contains(x, y))
}

/// Relative pointer motion with walls: the pointer passes from one monitor to the
/// next only where they really touch (or face each other across a bezel gap). Where
/// the edge has nothing beside it, it is a wall: the pointer stops there and slides
/// along it instead of jumping to whichever monitor is nearest.
pub fn wall_motion(d: &Desk, from: (f64, f64), to: (f64, f64)) -> (f64, f64) {
    let rects: Vec<Rect> = d.outputs.iter().map(|o| o.rect()).collect();
    wall_motion_in(&rects, &links_now(d), from, to, 0)
}

fn wall_motion_in(rects: &[Rect], links: &[(usize, Side, usize)], from: (f64, f64), to: (f64, f64), depth: u32) -> (f64, f64) {
    let Some(cur) = output_in(rects, from.0, from.1) else { return to };
    let c = rects[cur];
    if c.contains(to.0, to.1) || depth > 2 {
        return to;
    }
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let (x0, x1, y0, y1) = (c.x as f64, c.x1() as f64, c.y as f64, c.y1() as f64);
    // Fraction of the step at which the pointer leaves `c` through a vertical / horizontal edge.
    let tx = if to.0 >= x1 { (x1 - from.0) / dx } else if to.0 < x0 { (x0 - from.0) / dx } else { f64::INFINITY };
    let ty = if to.1 >= y1 { (y1 - from.1) / dy } else if to.1 < y0 { (y0 - from.1) / dy } else { f64::INFINITY };
    const EPS: f64 = 1e-3;
    let vertical_edge = tx <= ty;
    let probe = if vertical_edge {
        let ey = from.1 + dy * tx.clamp(0.0, 1.0);
        (if dx > 0.0 { x1 } else { x0 - EPS }, ey.clamp(y0, y1 - EPS))
    } else {
        let ex = from.0 + dx * ty.clamp(0.0, 1.0);
        (ex.clamp(x0, x1 - EPS), if dy > 0.0 { y1 } else { y0 - EPS })
    };
    if let Some(o) = output_in(rects, probe.0, probe.1) {
        // A neighbour really touches this spot of the edge: go on into it.
        if output_in(rects, to.0, to.1).is_some() {
            return to;
        }
        let r = rects[o];
        return (to.0.clamp(r.x as f64, r.x1() as f64 - EPS), to.1.clamp(r.y as f64, r.y1() as f64 - EPS));
    }
    // Nothing touches here. A passage of the user's own out of this edge goes first.
    let side = match (vertical_edge, dx > 0.0, dy > 0.0) {
        (true, true, _) => Side::Right,
        (true, false, _) => Side::Left,
        (false, _, true) => Side::Bottom,
        (false, _, false) => Side::Top,
    };
    let exit = probe;
    if let Some(t) = link_for(rects, links, cur, side, exit) {
        let over = match side {
            Side::Right => to.0 - x1,
            Side::Left => x0 - to.0,
            Side::Bottom => to.1 - y1,
            Side::Top => y0 - to.1,
        };
        return through_link(c, rects[t], side, exit, over);
    }
    // A monitor across a bezel gap still counts.
    // Judged where the pointer meets the edge, not where the step would end.
    let across = if vertical_edge { (to.0, probe.1) } else { (probe.0, to.1) };
    if let Some(p) = cross_gap_in(rects, from, across, Some(vertical_edge)) {
        return p;
    }
    // A wall: stop at it and keep the motion along it.
    let slid = if vertical_edge { (to.0.clamp(x0, x1 - EPS), to.1) } else { (to.0, to.1.clamp(y0, y1 - EPS)) };
    let start = if vertical_edge { (slid.0, from.1) } else { (from.0, slid.1) };
    wall_motion_in(rects, links, start, slid, depth + 1)
}

// ------------------------------------------------------------------ for the map in «Параметры»

/// A point just past edge `side` of `r`, at fraction `f` along it, `out` px out.
fn past(r: Rect, side: Side, f: f64, out: f64) -> (f64, f64) {
    let (x0, y0, x1, y1) = (r.x as f64, r.y as f64, r.x1() as f64, r.y1() as f64);
    match side {
        Side::Left => (x0 - out, y0 + f * (y1 - y0)),
        Side::Right => (x1 - 1e-3 + out, y0 + f * (y1 - y0)),
        Side::Top => (x0 + f * (x1 - x0), y0 - out),
        Side::Bottom => (x0 + f * (x1 - x0), y1 - 1e-3 + out),
    }
}

/// Runs of `ok` over N samples along an edge, as fractions.
fn runs(n: usize, ok: impl Fn(f64) -> bool) -> Vec<(f64, f64)> {
    let mut v = Vec::new();
    let mut start: Option<f64> = None;
    for k in 0..=n {
        let f = (k as f64 + 0.5) / n as f64;
        let on = k < n && ok(f);
        match (on, start) {
            (true, None) => start = Some(k as f64 / n as f64),
            (false, Some(a)) => {
                v.push((a, (k as f64 / n as f64).min(1.0)));
                start = None;
            }
            _ => {}
        }
    }
    v
}

/// Whether the pointer leaves output `i` by itself across `side` at fraction `f` (to a
/// neighbour it touches, or across a gap), passages aside.
fn leaves_alone(rects: &[Rect], i: usize, side: Side, f: f64) -> bool {
    let r = rects[i];
    let p = wall_motion_in(rects, &[], past(r, side, f, -2.0), past(r, side, f, 80.0), 0);
    output_in(rects, p.0, p.1).is_some_and(|o| o != i)
}

fn samples(r: Rect, side: Side) -> usize {
    let len = if side.vertical() { r.h } else { r.w } as f64;
    (len / 8.0).clamp(24.0, 160.0) as usize
}

/// Where the pointer crosses on its own (touching edges, bezel gaps), with no passages:
/// (output, edge, from, to) as fractions along the edge.
pub fn auto_passages(rects: &[Rect]) -> Vec<(usize, Side, f64, f64)> {
    let mut v = Vec::new();
    for (i, &r) in rects.iter().enumerate() {
        for side in Side::ALL {
            for (a, b) in runs(samples(r, side), |f| leaves_alone(rects, i, side, f)) {
                v.push((i, side, a, b));
            }
        }
    }
    v
}

/// The parts of edge `side` of output `i` where a passage can work (fractions): where the
/// pointer does not leave by itself already.
pub fn free_parts(rects: &[Rect], i: usize, side: Side) -> Vec<(f64, f64)> {
    let Some(&r) = rects.get(i) else { return vec![] };
    runs(samples(r, side), |f| !leaves_alone(rects, i, side, f))
}

/// `sideways`: only across a left/right edge (true) or a top/bottom one (false); None: either.
fn cross_gap_in(rects: &[Rect], from: (f64, f64), to: (f64, f64), sideways: Option<bool>) -> Option<(f64, f64)> {
    let cur = output_in(rects, from.0, from.1)?;
    let c = rects[cur];
    let (mut dx, mut dy) = (to.0 - from.0, to.1 - from.1);
    // Leaving through the bottom with a little sideways drift is not a move to the side.
    match sideways {
        Some(true) => dy = 0.0,
        Some(false) => dx = 0.0,
        None => {}
    }
    let mut best: Option<(f64, (f64, f64))> = None;
    for (i, &r) in rects.iter().enumerate() {
        if i == cur {
            continue;
        }
        let cand = if dx > 0.0 && r.x >= c.x1() && to.1 >= r.y as f64 && to.1 < r.y1() as f64 {
            Some(((r.x - c.x1()) as f64, (r.x as f64 + (to.0 - c.x1() as f64).max(0.0), to.1)))
        } else if dx < 0.0 && r.x1() <= c.x && to.1 >= r.y as f64 && to.1 < r.y1() as f64 {
            Some(((c.x - r.x1()) as f64, (r.x1() as f64 - 1.0 - (c.x as f64 - to.0).max(0.0), to.1)))
        } else if dy > 0.0 && r.y >= c.y1() && to.0 >= r.x as f64 && to.0 < r.x1() as f64 {
            Some(((r.y - c.y1()) as f64, (to.0, r.y as f64 + (to.1 - c.y1() as f64).max(0.0))))
        } else if dy < 0.0 && r.y1() <= c.y && to.0 >= r.x as f64 && to.0 < r.x1() as f64 {
            Some(((c.y - r.y1()) as f64, (to.0, r.y1() as f64 - 1.0 - (c.y as f64 - to.1).max(0.0))))
        } else {
            None
        };
        // Only a real bezel gap counts: no other monitor may stand in the band between the
        // two where they face each other (at any point of that span), else the pointer would
        // fly under or over it to a far one. A monitor off to the side of both, only level
        // with the gap, is not between them.
        let horizontal = dx != 0.0 && (r.x >= c.x1() || r.x1() <= c.x);
        let (lo, hi) = if horizontal {
            if r.x >= c.x1() { (c.x1(), r.x) } else { (r.x1(), c.x) }
        } else if r.y >= c.y1() {
            (c.y1(), r.y)
        } else {
            (r.y1(), c.y)
        };
        let (flo, fhi) = if horizontal { (c.y.max(r.y), c.y1().min(r.y1())) } else { (c.x.max(r.x), c.x1().min(r.x1())) };
        let blocked = rects.iter().enumerate().any(|(j, o)| {
            j != cur
                && j != i
                && if horizontal { o.x < hi && o.x1() > lo && o.y < fhi && o.y1() > flo } else { o.y < hi && o.y1() > lo && o.x < fhi && o.x1() > flo }
        });
        if let Some((dist, p)) = cand.filter(|_| !blocked) {
            if best.map_or(true, |b| dist < b.0) {
                best = Some((dist, p));
            }
        }
    }
    let (_, (x, y)) = best?;
    // Land inside the target monitor.
    let o = output_in(rects, x, y).or_else(|| rects.iter().position(|r| r.inflate(1).contains(x, y)))?;
    let r = rects[o];
    Some((x.clamp(r.x as f64, r.x1() as f64 - 1.0), y.clamp(r.y as f64, r.y1() as f64 - 1.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lbm_three_monitors_are_squared() {
        let pixels = [[0, 0, 3440, 1440], [3440, 364, 2560, 1080], [-1080, -154, 1080, 1920]];
        let mut planes = [[0.0, 0.31, 1048.0, 441.0], [1088.0, 201.32, 673.0, 241.4], [-336.0, -18.72, 296.0, 532.27]];
        square_planes(&pixels, &mut planes);
        assert!((planes[1][2] - 241.4 * 2560.0 / 1080.0).abs() < 1e-9);
        assert!((planes[2][0] + planes[2][2] - -40.0).abs() < 1e-9);
    }

    // Primary 3440x1440 at 0,0; a lower monitor glued to its right edge from y = 600.
    const WALLS: [Rect; 2] = [Rect::new(0, 0, 3440, 1440), Rect::new(3440, 600, 2560, 1080)];

    #[test]
    fn wall_stops_pointer_above_lower_neighbour() {
        // Fast flick right at y = 550, just above the neighbour's top: no jump onto it.
        let p = wall_motion_in(&WALLS, &[], (3400.0, 550.0), (3500.0, 560.0), 0);
        assert!(p.0 < 3440.0 && p.0 >= 3439.0, "{p:?}");
        assert_eq!(p.1, 560.0); // slides along the wall
    }

    #[test]
    fn pointer_crosses_where_monitors_touch() {
        let p = wall_motion_in(&WALLS, &[], (3400.0, 700.0), (3500.0, 710.0), 0);
        assert_eq!(p, (3500.0, 710.0));
    }

    #[test]
    fn diagonal_through_the_corner_is_blocked() {
        // Starts above the neighbour, ends inside it, but leaves through the wall part.
        let p = wall_motion_in(&WALLS, &[], (3430.0, 585.0), (3460.0, 615.0), 0);
        assert!(p.0 < 3440.0, "{p:?}");
    }

    #[test]
    fn no_flight_under_a_monitor_to_a_far_one() {
        // Your layout: portrait left (tall), primary, right one lower than the primary's bottom.
        let r = [Rect::new(-983, -62, 983, 1747), Rect::new(0, 0, 3440, 1440), Rect::new(3440, 646, 1944, 820)];
        // Along the right monitor's bottom (below the primary) to the left: a wall, not the portrait.
        let p = wall_motion_in(&r, &[], (3460.0, 1460.0), (3420.0, 1460.0), 0);
        assert!(p.0 >= 3440.0, "{p:?}");
        // A real bezel gap (nothing between) is still crossed.
        let g = [Rect::new(0, 0, 1000, 1000), Rect::new(1100, 0, 1000, 1000)];
        let q = wall_motion_in(&g, &[], (990.0, 500.0), (1010.0, 500.0), 0);
        assert!(q.0 >= 1100.0, "{q:?}");
    }

    #[test]
    fn bottom_edge_of_the_main_monitor_is_a_wall() {
        // Nothing under the primary; the side ones reach lower. Down with a drift either way:
        // stays on the primary's bottom row.
        let r = [Rect::new(-983, -62, 983, 1747), Rect::new(0, 0, 3440, 1440), Rect::new(3440, 646, 1944, 820)];
        for (from, to) in [((3000.0, 1430.0), (3010.0, 1460.0)), ((500.0, 1430.0), (490.0, 1460.0)), ((3436.0, 1435.0), (3439.0, 1460.0))] {
            let p = wall_motion_in(&r, &[], from, to, 0);
            assert!(r[1].contains(p.0, p.1), "{from:?} -> {to:?} gave {p:?}");
        }
    }

    // The layout of 2026-12-09: two monitors stacked on the left with a 54 px bezel gap
    // between them, the ultrawide main one to their right, taller than the gap.
    const STACK: [Rect; 3] = [Rect::new(1902, 0, 3440, 1440), Rect::new(172, 47, 1730, 973), Rect::new(0, 1074, 1902, 802)];

    #[test]
    fn gap_between_stacked_monitors_is_crossed() {
        // Down out of the upper left one: across the gap onto the lower one, the main
        // monitor beside them is not «between».
        let p = wall_motion_in(&STACK, &[], (1000.0, 1015.0), (1002.0, 1030.0), 0);
        assert!(STACK[2].contains(p.0, p.1), "{p:?}");
        // And back up.
        let q = wall_motion_in(&STACK, &[], (1000.0, 1080.0), (1000.0, 1065.0), 0);
        assert!(STACK[1].contains(q.0, q.1), "{q:?}");
    }

    #[test]
    fn a_passage_goes_where_a_wall_stood() {
        // Side by side with nothing facing: right edge of 0 is a wall without a passage.
        let r = [Rect::new(0, 0, 1000, 1000), Rect::new(1000, 1200, 800, 600)];
        let p = wall_motion_in(&r, &[], (990.0, 500.0), (1010.0, 500.0), 0);
        assert!(r[0].contains(p.0, p.1), "{p:?}");
        // With one: out at the same fraction of the edge (they do not face each other).
        let links = [(0, Side::Right, 1), (1, Side::Left, 0)];
        let p = wall_motion_in(&r, &links, (990.0, 500.0), (1010.0, 500.0), 0);
        assert!(r[1].contains(p.0, p.1), "{p:?}");
        assert!((p.1 - 1500.0).abs() < 1.0, "{p:?}");
        assert!((p.0 - 1010.0).abs() < 1e-6, "{p:?}");
        // And back through the other end.
        let q = wall_motion_in(&r, &links, (1005.0, 1500.0), (995.0, 1500.0), 0);
        assert!(r[0].contains(q.0, q.1), "{q:?}");
    }

    #[test]
    fn a_passage_keeps_the_place_where_monitors_face() {
        // Stacked with a gap and a third monitor standing in it: no crossing on its own…
        let r = [Rect::new(0, 0, 1000, 500), Rect::new(0, 700, 1000, 500), Rect::new(-400, 450, 600, 300)];
        let p = wall_motion_in(&r, &[], (700.0, 490.0), (700.0, 510.0), 0);
        assert!(r[0].contains(p.0, p.1), "{p:?}");
        // …with a passage, straight down at the same x.
        let links = [(0, Side::Bottom, 1), (1, Side::Top, 0)];
        let p = wall_motion_in(&r, &links, (700.0, 490.0), (700.0, 510.0), 0);
        assert!(r[1].contains(p.0, p.1) && (p.0 - 700.0).abs() < 1e-6, "{p:?}");
    }

    #[test]
    fn links_are_one_per_pair_of_edges() {
        let mut c = DisplayConfig::default();
        assert!(add_link(&mut c, Link { a: "A".into(), side: Side::Bottom, b: "B".into() }));
        assert!(!add_link(&mut c, Link { a: "B".into(), side: Side::Top, b: "A".into() }));
        assert!(!add_link(&mut c, Link { a: "A".into(), side: Side::Left, b: "A".into() }));
        assert!(add_link(&mut c, Link { a: "A".into(), side: Side::Left, b: "B".into() }));
        assert_eq!(c.links.len(), 2);
    }

    #[test]
    fn glue_closes_horizontal_gaps_only() {
        // portrait | 40 mm | primary | 37 mm | 25"
        let planes = [[0.0, 0.0, 1050.0, 441.0], [1088.0, 201.0, 572.0, 241.0], [-339.0, -18.0, 299.0, 532.0]];
        let s = glue_shifts(&planes, true);
        assert_eq!(s[2], 0.0);
        assert!((s[0] - 40.0).abs() < 1e-9); // primary moves left onto the portrait's edge
        assert!((s[1] - 78.0).abs() < 1e-9); // 25" closes both gaps
        assert_eq!(glue_shifts(&planes, false), vec![0.0; 3]);
    }
}
