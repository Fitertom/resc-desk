//! «Параметры»: resc-desk's settings app, a window of its own like Windows Settings
//! (`resc-desk settings [look|displays|about]`, Win+I, the gear in «Пуск»). Laid out like
//! Liquify's settings tab (`Liquify_last/src/screens/settings.rs`): pages on the left,
//! cards on the right (name, description, and a switch, a slider or a button). The switch
//! and the slider are Liquify's, size for size: the switch's knob is a spring (0.34 s,
//! damping 0.66) that stretches with its speed while the track's color follows it.
//!
//! It reads and changes the compositor through the control socket (ipc.rs `state`,
//! `glass`, `ui-scale`, `glue`, `calibrate`, `save`).
use crate::anim::{Drop, Spring};
use crate::client::{Ev, Window};
use crate::font;
use crate::geom::Rect;
use crate::glass::sd_squircle;
use crate::render::{argb, blend, Canvas, Xf};

const SIDE_W: i32 = 230;
/// `.vsett` side padding, card padding, gap between a card's text and its control.
const PAD: i32 = 24;
const CARD_PAD: i32 = 16;
const GAP: i32 = 16;
const SWITCH_W: f32 = 44.0;
const SWITCH_H: f32 = 26.0;
const KNOB: f32 = 20.0;
const SLIDER_H: i32 = 30;
const SLIDER_KNOB: f32 = 18.0;
const DESC_LINE: i32 = 17; // 13 px × 1.3
const NAV_H: i32 = 40;
const BTN_W: i32 = 132;
const BTN_H: i32 = 32;
const TOP: i32 = 78;
/// The settings window is drawn at most once per this many ms (60 Hz).
const FRAME_MS: u64 = 16;
/// The ambient color (look.rs: the wallpaper's, as Liquify takes a cover's), straight RGB.
fn accent_rgb() -> [f32; 3] {
    let c = crate::look::accent();
    [(c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0]
}

const UI_MIN: f64 = 0.75;
const UI_MAX: f64 = 2.5;
const UI_STEP: f64 = 0.25;

const KEY_UP: u32 = 103;
const KEY_DOWN: u32 = 108;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Look,
    Glass,
    Wallpaper,
    Displays,
    /// A small screen on the cooler or in the case (hongtai-panel), and the light shows.
    Lcd,
    Rgb,
    Sound,
    Bluetooth,
    Net,
    Mouse,
    About,
}

const PAGES: [(Page, &str, &str); 11] = [
    (Page::Look, "Оформление", "preferences-desktop-theme"),
    (Page::Glass, "Стекло", "preferences-desktop-effects;preferences-system-windows;preferences-desktop-theme"),
    (Page::Wallpaper, "Обои", "preferences-desktop-wallpaper;preferences-desktop-background"),
    (Page::Displays, "Мониторы", "preferences-desktop-display"),
    (Page::Lcd, "Мини-экран", "video-display;computer;preferences-desktop-display"),
    (Page::Rgb, "Подсветка", "preferences-color;applications-graphics;preferences-desktop-theme"),
    (Page::Sound, "Звук", "preferences-desktop-sound;audio-volume-high;multimedia-volume-control"),
    (Page::Bluetooth, "Bluetooth", "bluetooth;preferences-system-bluetooth;bluetooth-active;blueman"),
    (Page::Net, "Сеть", "network-wireless;preferences-system-network;network-workgroup"),
    (Page::Mouse, "Мышь", "input-mouse;preferences-desktop-peripherals;input-mouse-symbolic"),
    (Page::About, "О системе", "computer;help-about"),
];

/// «Мышь»: the actions to pick for a button (label, mousebind.rs action).
const MOUSE_ACTS: [(&str, &str); 31] = [
    ("Как обычно", "default"),
    ("Ничего", "none"),
    ("G-Shift — зажать для второго слоя", "gshift"),
    ("Копировать (Ctrl+C)", "key ctrl+c"),
    ("Вставить (Ctrl+V)", "key ctrl+v"),
    ("Вырезать (Ctrl+X)", "key ctrl+x"),
    ("Отменить (Ctrl+Z)", "key ctrl+z"),
    ("Повторить (Ctrl+Shift+Z)", "key ctrl+shift+z"),
    ("Назад (Alt+←)", "key alt+left"),
    ("Вперёд (Alt+→)", "key alt+right"),
    ("Новая вкладка (Ctrl+T)", "key ctrl+t"),
    ("Закрыть вкладку (Ctrl+W)", "key ctrl+w"),
    ("Следующая вкладка (Ctrl+Tab)", "key ctrl+tab"),
    ("Предыдущая вкладка (Ctrl+Shift+Tab)", "key ctrl+shift+tab"),
    ("«Пуск» (Win)", "key super"),
    ("Представление задач (Win+Tab)", "key super+tab"),
    ("Переключить окно (Alt+Tab)", "key alt+tab"),
    ("Закрыть окно (Alt+F4)", "key alt+f4"),
    ("Снимок области (Win+Shift+S)", "key super+shift+s"),
    ("Буфер обмена (Win+V)", "key super+v"),
    ("Проводник (Win+E)", "key super+e"),
    ("Пауза / воспроизведение", "key playpause"),
    ("Следующий трек", "key nextsong"),
    ("Предыдущий трек", "key previoussong"),
    ("Громче", "key volumeup"),
    ("Тише", "key volumedown"),
    ("Без звука", "key mute"),
    ("Автокликер левой: 15 в секунду, пока держишь", "click left 15"),
    ("Автокликер левой: 30 в секунду, пока держишь", "click left 30"),
    ("Автокликер левой: 15 в секунду, нажал — включён, ещё раз — выключен", "click left 15 toggle"),
    ("Автокликер правой: 15 в секунду, пока держишь", "click right 15"),
];

/// Wallpaper tiles: size of a thumbnail.
const TW: usize = 320;
const TH: usize = 180;
const TILE_GAP: i32 = 12;
const TILE_LABEL: i32 = 24;
/// «Своё действие»'s field.
const EDIT_H: i32 = 38;
/// The mouse's picture (logical px; mousepic.rs units × 1), and its labels' width and spacing.
const PIC_H: i32 = 360;
const PIC_LABEL_W: i32 = 190;
const PIC_GAP: f32 = 40.0;
const DEV_ROW: i32 = 38;
/// «Удалить» at the right end of a paired Bluetooth device's row.
const BT_FORGET_W: i32 = 84;

/// The monitor layout's height on the «Мониторы» page.
const PLANE_H: i32 = 300;

#[derive(Clone, Copy, PartialEq)]
enum Sw {
    Frost,
    Glue,
    OutMute,
    InMute,
    /// The chosen monitor: the main one, on, VRR, HDR.
    Primary,
    MonOn,
    Vrr,
    Hdr,
    /// The taskbar on every monitor.
    TbAll,
    TbAuto,
    /// The system's sounds (chime.rs).
    Sounds,
    /// Every animation ten times slower.
    AnimSlow,
    /// Animations at all.
    Anims,
    TbDesk,
    /// The Bluetooth adapter's power.
    BtPower,
    /// The live wallpaper «Частицы», and over the picture.
    Live,
    LivePic,
    /// «Стекло» → «Отдельное приложение»: glass under all of the chosen app's window.
    AppGlass,
    /// «Сеть»: the hotspot (net.rs).
    Hotspot,
    /// «Мини-экран»: the sensors over the pictures.
    LcdOverlay,
}

/// A text field: the mouse button's own action, the hotspot's name and password.
#[derive(Clone, Copy, PartialEq)]
enum Fld {
    Mouse,
    HsName,
    HsPass,
}

#[derive(Clone, Copy, PartialEq)]
enum Sl {
    Blur,
    Bezel,
    WinBezel,
    UiScale,
    OutVol,
    InVol,
    /// The chosen glass place's dim, blur and edge.
    PDim,
    PBlur,
    PBezel,
    /// The chosen app's window corners.
    PRadius,
    /// «Мини-экран»: the backlight.
    LcdBri,
}

/// A choice of one among a few (life.rs: how programs start and windows close).
#[derive(Clone, Copy, PartialEq)]
enum Ch {
    Launch,
    Close,
    /// Which glass place the sliders below set.
    Place,
    /// Monitors: how several are used (Win+P), which one the cards below set, and its
    /// size, refresh and rotation.
    Project,
    Mon,
    Res,
    Hz,
    Rot,
    /// «Мышь»: the button, its layer (as is, with G-Shift), its action.
    MBtn,
    MLayer,
    MAct,
    /// «Обои»: all the monitors, or which one gets a picture of its own.
    WallMon,
    /// «Стекло»: the app whose glass the cards below set, a list that drops down.
    App,
    /// «Сеть»: the hotspot's band.
    Band,
    /// «Мини-экран»: what it shows, how, and how it is mounted (minipanel.rs).
    LcdMode,
    LcdLayout,
    LcdVis,
    LcdFit,
    LcdFps,
    LcdRot,
}

const ALL_CH: [Ch; 20] = [Ch::Launch, Ch::Close, Ch::Place, Ch::Project, Ch::Mon, Ch::Res, Ch::Hz, Ch::Rot, Ch::MBtn, Ch::MLayer, Ch::MAct, Ch::WallMon, Ch::App, Ch::Band, Ch::LcdMode, Ch::LcdLayout, Ch::LcdVis, Ch::LcdFit, Ch::LcdFps, Ch::LcdRot];

const BANDS: [&str; 2] = ["2,4 ГГц — дальше бьёт и проходит сквозь стены", "5 ГГц — быстрее и с меньшей задержкой: для VR по воздуху"];

const ROTATIONS: [&str; 4] = ["Без поворота", "90° — портрет", "180° — вверх ногами", "270° — портрет, наоборот"];

impl Ch {
    fn idx(self) -> usize {
        self as usize
    }
}

fn hz_name(mhz: i32) -> String {
    if mhz % 1000 == 0 {
        format!("{} Гц", mhz / 1000)
    } else {
        format!("{:.2} Гц", mhz as f64 / 1000.0)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Btn {
    Calibrate,
    /// «Обои»: the chosen monitor back to the picture of all the others.
    WallAll,
    /// «О системе»: check for, install, or start the new version (update.rs).
    Update,
    /// «Стекло» → «Отдельное приложение»: back to the defaults.
    AppReset,
    /// «Мини-экран»: hongtai-panel's own window (pictures and videos).
    LcdGui,
    /// «Подсветка»: play or stop the show `shows[i]`; put back lights a broken show left.
    Show(u8),
    Restore,
}

/// Where the update is (update.rs runs on a thread of its own).
enum Upd {
    Idle,
    Busy(&'static str),
    UpToDate,
    Newer(crate::update::Release),
    Installed(String),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Ctl {
    None,
    Switch(Sw),
    Slider(Sl),
    Button(Btn, &'static str),
    /// The wallpaper tiles.
    Walls,
    /// The outputs (false) or inputs (true) to choose from.
    Devices(bool),
    /// One of a few named options.
    Choice(Ch),
    /// The monitors on the desk, to drag about.
    Plane,
    /// Bluetooth devices: paired (false) or found nearby (true).
    Bt(bool),
    /// A line of text: the chosen mouse button's action (a macro, an autoclicker of one's
    /// own), the hotspot's name or password.
    Edit(Fld),
    /// «Мышь»: the mouse drawn, its buttons named (mousepic.rs).
    MousePic,
}

// ------------------------------------------------------------------ the compositor's state

struct Out {
    name: String,
    pw: i32,
    ph: i32,
    mhz: i32,
    plane: [f64; 4],
    scale: f64,
    /// Where it is on the desk (logical px; `state`'s «logical»).
    lr: Rect,
}

/// A connected monitor: what it does and can do (`state`: «mon», «mode»).
#[derive(Clone, Default)]
struct Mon {
    name: String,
    on: bool,
    w: i32,
    h: i32,
    mhz: i32,
    rot: u16,
    vrr_cap: bool,
    vrr: bool,
    hdr_cap: bool,
    hdr: bool,
    primary: bool,
    mirror: Option<String>,
    modes: Vec<(i32, i32, i32)>,
}

#[derive(Default)]
struct Model {
    /// The passages between monitors (layout.rs Link): from, its edge, to.
    links: Vec<(String, crate::layout::Side, String)>,
    frosted: bool,
    blur: f32,
    max_blur: f32,
    bezel: f32,
    win_bezel: f32,
    max_bezel: f32,
    ui_scale: f64,
    glue: bool,
    /// How programs start and windows close (life.rs).
    anim_launch: usize,
    anim_close: usize,
    /// The current wallpaper (None: the built-in one).
    wallpaper: Option<String>,
    /// Monitors' own pictures: output name, path.
    wallpapers: Vec<(String, String)>,
    /// Each glass place: its key (look.rs PLACES, then `app:ID` of programs with glass of
    /// their own), its name, its dim, blur and edge.
    places: Vec<(String, String, [f32; 3])>,
    /// «Стекло» → «Отдельное приложение»: every open program and those set apart (`appwin`).
    wins: Vec<WinRow>,
    renderer: String,
    session: String,
    outputs: Vec<Out>,
    mons: Vec<Mon>,
    /// Win+P's way (monitors::PROJECTS).
    project: usize,
    taskbar_all: bool,
    taskbar_autohide: bool,
    taskbar_keep_desktop: bool,
    /// The mouse's bindings: button, layer, action (mousebind.rs).
    mbinds: Vec<(String, u8, String)>,
    /// The live wallpaper: on, over the picture.
    live: bool,
    live_pic: bool,
    sounds: bool,
    anim_slow: bool,
    anims: bool,
    error: Option<String>,
}

/// One program's window (`state`: «appwin»): its id, whether it was set apart, glass under all
/// of it, its corners, its name.
#[derive(Clone, Default)]
struct WinRow {
    id: String,
    own: bool,
    on: bool,
    radius: f32,
    name: String,
}

/// «Где»: the desk's own places (look.rs PLACES), then «Отдельное приложение».
const FIXED_PLACES: usize = 5;

fn fetch() -> Model {
    let mut m = Model { max_blur: 40.0, max_bezel: 48.0, ui_scale: 1.0, project: 2, ..Default::default() };
    let names = ["Проводник", "Параметры", "Календарь", "Таймер", "Заголовки остальных окон"];
    m.places = crate::look::PLACES.iter().zip(names).map(|(p, n)| (p.key().to_string(), n.to_string(), [0.0; 3])).collect();
    let text = match crate::ipc::request("state") {
        Ok(t) => t,
        Err(e) => {
            m.error = Some(e);
            return m;
        }
    };
    for line in text.lines() {
        let (k, v) = line.split_once(' ').unwrap_or((line, ""));
        let n: Vec<&str> = v.split_whitespace().collect();
        let f = |i: usize| n.get(i).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
        match k {
            "glass" => {
                m.frosted = f(0) != 0.0;
                m.blur = f(1) as f32;
            }
            "max_blur" => m.max_blur = f(0) as f32,
            "bezel" => {
                m.bezel = f(0) as f32;
                m.win_bezel = f(1) as f32;
                m.max_bezel = (f(2) as f32).max(1.0);
            }
            "ui_scale" => m.ui_scale = f(0),
            "appwin" if n.len() >= 4 => m.wins.push(WinRow {
                id: n[0].to_string(),
                own: n[1] == "1",
                on: n[2] == "1",
                radius: f(3) as f32,
                name: if n.len() > 4 { n[4..].join(" ") } else { n[0].to_string() },
            }),
            "place" if n.len() >= 4 => {
                let v = [f(1) as f32, f(2) as f32, f(3) as f32];
                match m.places.iter_mut().find(|p| p.0 == n[0]) {
                    Some(p) => p.2 = v,
                    // A program with glass of its own.
                    None => {
                        let name = if n.len() > 4 { n[4..].join(" ") } else { n[0].trim_start_matches("app:").to_string() };
                        m.places.push((n[0].to_string(), name, v));
                    }
                }
            }
            "anim" => {
                m.anim_launch = f(0) as usize;
                m.anim_close = f(1) as usize;
            }
            "wallpaper_on" => {
                if let Some((o, p)) = v.split_once(' ') {
                    m.wallpapers.push((o.to_string(), p.to_string()));
                }
            }
            "wallpaper" => m.wallpaper = (v != "default" && !v.is_empty()).then(|| v.to_string()),
            "glue" => m.glue = f(0) != 0.0,
            "link" if n.len() >= 3 => {
                if let Some(side) = crate::layout::Side::from_key(n[1]) {
                    m.links.push((n[0].to_string(), side, n[2].to_string()));
                }
            }
            "renderer" => m.renderer = v.to_string(),
            "session" => m.session = v.to_string(),
            "project" => m.project = crate::monitors::PROJECTS.iter().position(|p| p.key() == v).unwrap_or(2),
            "taskbar" => m.taskbar_all = v != "main",
            "taskbar_autohide" => m.taskbar_autohide = v == "on",
            "taskbar_keep_desktop" => m.taskbar_keep_desktop = v == "on",
            "mbind" if n.len() >= 3 => {
                if let Ok(layer) = n[1].parse::<u8>() {
                    m.mbinds.push((n[0].to_string(), layer, n[2..].join(" ")));
                }
            }
            "livewall" => {
                m.live = v != "off";
                m.live_pic = v == "picture";
            }
            "sounds" => m.sounds = v != "off",
            "anim_slow" => m.anim_slow = v == "on",
            "animations" => m.anims = v != "off",
            "mon" if n.len() >= 12 => m.mons.push(Mon {
                name: n[0].to_string(),
                on: n[1] == "1",
                w: f(2) as i32,
                h: f(3) as i32,
                mhz: f(4) as i32,
                rot: f(5) as u16,
                vrr_cap: n[6] == "1",
                vrr: n[7] == "1",
                hdr_cap: n[8] == "1",
                hdr: n[9] == "1",
                primary: n[10] == "1",
                mirror: (n[11] != "-").then(|| n[11].to_string()),
                modes: Vec::new(),
            }),
            "mode" if n.len() >= 4 => {
                if let Some(mo) = m.mons.iter_mut().find(|x| x.name == n[0]) {
                    mo.modes.push((f(1) as i32, f(2) as i32, f(3) as i32));
                }
            }
            "output" if n.len() >= 9 => m.outputs.push(Out {
                name: n[0].to_string(),
                pw: f(1) as i32,
                ph: f(2) as i32,
                mhz: f(3) as i32,
                plane: [f(4), f(5), f(6), f(7)],
                scale: f(8),
                lr: Rect::default(),
            }),
            "logical" if n.len() >= 5 => {
                if let Some(o) = m.outputs.iter_mut().find(|o| o.name == n[0]) {
                    o.lr = Rect::new(f(1) as i32, f(2) as i32, f(3) as i32, f(4) as i32);
                }
            }
            _ => {}
        }
    }
    m
}

fn send(cmd: &str) {
    if let Err(e) = crate::ipc::request(cmd) {
        eprintln!("settings: {cmd}: {e}");
    }
}

// ------------------------------------------------------------------ motion

/// Everything that moves, keyed by what it belongs to. `sync_anims` points every spring at
/// what the state says each frame; drawing reads the springs only. A key seen for the first
/// time starts at rest on its target (nothing animates in from zero on opening).
#[derive(Clone, Copy, PartialEq)]
enum AK {
    Switch(Sw),
    Slider(Sl),
    NavHot(usize),
    Btn,
    WallHot(usize),
    WallSel(usize),
    DevHot(bool, usize),
    ChHot(Ch, usize),
}

/// The switch's spring (Liquify: 0.34 s, damping 0.66) and a quick, flat one for hover.
const SPR_SWITCH: (f32, f32) = (0.34, 0.66);
const SPR_HOVER: (f32, f32) = (0.16, 1.0);
const SPR_SEL: (f32, f32) = (0.30, 0.80);
/// A slider's knob: close behind the pointer while dragged, softer when it jumps.
const SPR_DRAG: (f32, f32) = (0.07, 1.0);
const SPR_SLIDE: (f32, f32) = (0.30, 0.86);

#[derive(Default)]
struct Anims(Vec<(AK, Spring)>);

impl Anims {
    fn drive(&mut self, k: AK, target: f32, (response, damping): (f32, f32)) {
        match self.0.iter_mut().find(|(key, _)| *key == k) {
            Some((_, s)) => {
                s.response = response;
                s.damping = damping;
                s.to(target);
            }
            None => self.0.push((k, Spring::new(target, response, damping))),
        }
    }

    fn spring(&self, k: AK) -> Spring {
        self.0.iter().find(|(key, _)| *key == k).map_or(Spring::new(0.0, 0.3, 1.0), |(_, s)| *s)
    }

    fn get(&self, k: AK) -> f32 {
        self.spring(k).value
    }

    fn step(&mut self, dt: f32) -> bool {
        let mut any = false;
        for (_, s) in &mut self.0 {
            any |= s.step(dt);
        }
        any
    }

    fn moving(&self) -> bool {
        self.0.iter().any(|(_, s)| s.moving())
    }
}

fn on(v: bool) -> f32 {
    if v { 1.0 } else { 0.0 }
}

/// A device's row in its list.
fn dev_rect(at: Rect, i: usize) -> Rect {
    Rect::new(at.x - 8, at.y + i as i32 * DEV_ROW, at.w + 16, DEV_ROW - 4)
}

// ------------------------------------------------------------------ the app

struct App {
    m: Model,
    page: Page,
    /// Scroll offset of the cards, a spring (the wheel moves its target).
    scroll: Spring,
    anims: Anims,
    /// The page list's selection, flowing between pages.
    nav: Drop,
    /// The chosen output (0) and input (1) device, flowing between rows.
    devs: [Option<Drop>; 2],
    /// The chosen option of each `Ch`, flowing between rows.
    chs: [Option<Drop>; 20],
    /// «Обои»: 0 all the monitors, else the monitor (`m.mons[i - 1]`) whose own picture the tiles set.
    wall_mon: usize,
    /// The glass place the «Стекло» page sets.
    place: usize,
    /// «Где» is «Отдельное приложение»: the app (its id) the cards set, and whether its list
    /// is dropped down.
    app_mode: bool,
    app_sel: String,
    app_open: bool,
    /// «Мышь»: the button and the layer the action list sets.
    mbtn: usize,
    mlayer: usize,
    /// «Своё действие»: the field, whether it is being typed in, and what was wrong.
    medit: crate::textedit::TextField,
    /// The field being typed in.
    medit_on: Option<Fld>,
    medit_err: Option<String>,
    /// «Сеть»: the hotspot as NetworkManager has it (None: not asked yet), what it will be
    /// made with (name, password, 5 GHz), what went wrong, when it was last read.
    hs: Option<crate::net::Hotspot>,
    hs_want: (String, String, bool),
    hs_err: Option<String>,
    hs_read: u64,
    /// Turned on at (ns), on 5 GHz: it has 15 s to come up.
    hs_start: Option<(u64, bool)>,
    /// The mouse's picture as last drawn: the part lit, the size (physical px), the pixels.
    mpic: std::cell::RefCell<Option<(Option<&'static str>, usize, Vec<u32>)>>,
    /// The update: its state, and the thread's answer to come.
    upd: Upd,
    upd_rx: Option<std::sync::mpsc::Receiver<Upd>>,
    /// The monitor the «Мониторы» page sets (its name), and a monitor being dragged on
    /// the layout.
    mon: String,
    pdrag: Option<PDrag>,
    /// A passage being drawn from a monitor's edge (`i`, `side`) on the layout.
    ldrag: Option<LDrag>,
    /// A page coming in: 0 → 1 (the cards fade in rising a little).
    page_t: Spring,
    /// The slider being dragged and its value (sent on release).
    drag: Option<Sl>,
    drag_val: f64,
    /// Under the pointer: a page (0..) or a button (100).
    hot: Option<usize>,
    ptr: Option<(f64, f64)>,
    w: i32,
    h: i32,
    /// Wallpapers on offer (None: the built-in one) and their thumbnails as they come.
    walls: Vec<(Option<String>, Option<Vec<u32>>)>,
    thumbs: Option<std::sync::mpsc::Receiver<(usize, Vec<u32>)>>,
    /// Sound: our own PulseAudio connection.
    pulse: Option<crate::pulse::Pulse>,
    audio: crate::pulse::Audio,
    pulse_err: Option<String>,
    /// Bluetooth (bt.rs): its thread, started with the page.
    bt: Option<crate::bt::Bt>,
    /// «Мини-экран»: hongtai-panel's config and service as last read; what went wrong.
    lcd: crate::minipanel::Lcd,
    lcd_err: Option<String>,
    /// A list that drops down (`App::drops`), opened: it shows every option until one is picked.
    ch_open: Option<Ch>,
    /// «Подсветка»: the shows (None: edit-lights not installed), the one playing, whether a
    /// broken show left the lights in its colours, when this was last read (ns).
    shows: Option<Vec<crate::minipanel::Show>>,
    show_on: Option<String>,
    lights_left: bool,
    show_read: u64,
}

/// A monitor dragged on the layout: its output, where it was taken (mm, from its corner),
/// the layout's scale held while dragging, and whether it moved.
#[derive(Clone, Copy)]
struct PDrag {
    i: usize,
    grab: (f64, f64),
    px: PXf,
    moved: bool,
}

/// A passage («шлейф») drawn from the knob on monitor `i`'s `side` toward the pointer.
#[derive(Clone, Copy)]
struct LDrag {
    i: usize,
    side: crate::layout::Side,
    px: PXf,
}

/// The knob on a monitor's edge on the layout (its middle), where a passage is drawn from.
fn knob(r: Rect, side: crate::layout::Side) -> (f64, f64) {
    use crate::layout::Side;
    let (cx, cy) = (r.x as f64 + r.w as f64 / 2.0, r.y as f64 + r.h as f64 / 2.0);
    match side {
        Side::Left => (r.x as f64, cy),
        Side::Right => (r.x1() as f64, cy),
        Side::Top => (cx, r.y as f64),
        Side::Bottom => (cx, r.y1() as f64),
    }
}

const KNOB_HIT: f64 = 12.0;
const UNLINK_R: f64 = 11.0;

/// A cable on the map (cables.rs), drawn: a dark band, eight wires (the first one red), and
/// a plug at each end. `ghost`: dimmer (being drawn, or one way only).
fn draw_cable(cv: &mut Canvas, clip: Rect, xf: Xf, pts: &[(f64, f64)], first: crate::layout::Side, ends: (bool, bool), ghost: bool, hot: bool) {
    if pts.len() < 2 {
        return;
    }
    let s = xf.scale as f32;
    let pp = |p: (f64, f64)| (xf.fx(p.0) as f32, xf.fy(p.1) as f32);
    let ph: Vec<(f32, f32)> = pts.iter().map(|p| pp(*p)).collect();
    const WIRES: usize = 8;
    let sp = 2.2 * s;
    let wide = WIRES as f32 * sp;
    let dim = |c: u32| if ghost { argb(255, ((c >> 16) & 0xff) * 6 / 10, ((c >> 8) & 0xff) * 6 / 10, (c & 0xff) * 6 / 10) } else { c };
    let poly = |cv: &mut Canvas, v: &[(f32, f32)], w: f32, c: u32| {
        for seg in v.windows(2) {
            cv.line(clip, seg[0], seg[1], w, c);
        }
    };
    let shadow: Vec<(f32, f32)> = ph.iter().map(|p| (p.0, p.1 + 3.0 * s)).collect();
    poly(cv, &shadow, wide + 5.0 * s, argb(255, 9, 7, 16));
    poly(cv, &ph, wide + 3.0 * s, dim(if hot { argb(255, 58, 47, 98) } else { argb(255, 38, 32, 54) }));
    let nrm: Vec<(f32, f32)> = (0..ph.len())
        .map(|i| {
            let (a, b) = (ph[i.saturating_sub(2)], ph[(i + 2).min(ph.len() - 1)]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = (dx * dx + dy * dy).sqrt().max(1e-4);
            (-dy / l, dx / l)
        })
        .collect();
    for w in 0..WIRES {
        let o = (w as f32 - (WIRES - 1) as f32 / 2.0) * sp;
        let line: Vec<(f32, f32)> = ph.iter().zip(&nrm).map(|(p, n)| (p.0 + n.0 * o, p.1 + n.1 * o)).collect();
        let c = if w == 0 { argb(255, 255, 93, 115) } else if w % 2 == 1 { argb(255, 217, 212, 239) } else { argb(255, 167, 161, 198) };
        poly(cv, &line, sp * 0.8, dim(c));
    }
    let ring = if hot { argb(255, 255, 93, 115) } else { crate::look::accent_light(0.2) };
    for (p, side, on) in [(pts[0], first, ends.0), (pts[pts.len() - 1], first.opposite(), ends.1)] {
        if on {
            plug(cv, clip, xf, p, side, wide / s + 8.0, 9.0, argb(255, 27, 22, 40), ring, false);
        }
    }
}

/// A plug (or port) on an edge: `len` along it, `depth` across (logical px).
fn plug(cv: &mut Canvas, clip: Rect, xf: Xf, p: (f64, f64), side: crate::layout::Side, len: f32, depth: f32, fill: u32, ring: u32, dots: bool) {
    let (w, h) = if side.vertical() { (depth, len) } else { (len, depth) };
    let r = Rect::new((p.0 - w as f64 / 2.0).round() as i32, (p.1 - h as f64 / 2.0).round() as i32, w.round() as i32, h.round() as i32);
    cv.rrect(clip, xf.r(r), xf.len(3), fill);
    cv.rrect_stroke(clip, xf.r(r), xf.len(3), 1.4, ring & 0xff_ffff, 255, 255);
    if dots {
        let s = xf.scale as f32;
        for k in -2..=2 {
            let o = k as f64 * 4.4;
            let c = if side.vertical() { (p.0, p.1 + o) } else { (p.0 + o, p.1) };
            let c = (xf.fx(c.0) as f32, xf.fy(c.1) as f32);
            cv.ring(clip, c, 0.6 * s, 1.0 * s, 0xb3ff_ffff);
        }
    }
}

/// One passage on the map (cables.rs's plan), drawn.
fn draw_one(app: &App, cv: &mut Canvas, vclip: Rect, xf: Xf, c: &crate::cables::Cable, ghost: bool, h: bool) {
    use crate::cables::Cable;
    let s = xf.scale as f32;
    let pp = |p: (f64, f64)| (xf.fx(p.0) as f32, xf.fy(p.1) as f32);
    match c {
        Cable::Wide { .. } => draw_wide(cv, vclip, xf, c, ghost, h),
        Cable::Path { pts, side } => draw_cable(cv, vclip, xf, pts, *side, (true, true), ghost, h),
        Cable::Stub { shut, tail } => {
            for (p, side) in shut {
                let (w, hh) = if side.vertical() { (7, 26) } else { (26, 7) };
                let r = Rect::new((p.0 - w as f64 / 2.0).round() as i32, (p.1 - hh as f64 / 2.0).round() as i32, w, hh);
                cv.rrect(vclip, xf.r(r), xf.len(2), argb(255, 27, 22, 40));
                cv.rrect_stroke(vclip, xf.r(r), xf.len(2), 1.3, 0xffb0bc, 255, 255);
            }
            if let Some((pts, side, c, to)) = tail {
                draw_cable(cv, vclip, xf, pts, *side, (true, false), true, h);
                let cc = pp(*c);
                let rr = 13.0 * s;
                let bb = Rect::new((cc.0 - rr).round() as i32, (cc.1 - rr).round() as i32, (2.0 * rr).round() as i32, (2.0 * rr).round() as i32);
                cv.rrect(vclip, bb, rr.round() as i32, argb(255, 27, 22, 40));
                cv.ring(vclip, cc, rr, 1.5 * s, argb(255, 255, 176, 188));
                let n = app.m.outputs.get(*to).and_then(|o| app.m.mons.iter().position(|m| m.name == o.name)).map_or(to + 1, |k| k + 1);
                // «→N»: the arrow drawn, the font has none.
                let t = n.to_string();
                let tw = font::text_width_w(&t, 12.0, font::W::Bold);
                let x0 = c.0 - (9.0 + tw as f64) / 2.0;
                let (a0, a1, ay) = (pp((x0, c.1)), pp((x0 + 7.0, c.1)), xf.fy(c.1) as f32);
                cv.line(vclip, a0, a1, 1.6 * s, 0xffff_ffff);
                cv.line(vclip, (a1.0 - 3.0 * s, ay - 3.0 * s), a1, 1.6 * s, 0xffff_ffff);
                cv.line(vclip, (a1.0 - 3.0 * s, ay + 3.0 * s), a1, 1.6 * s, 0xffff_ffff);
                font::draw_text_w(cv, vclip, xf, (x0 + 9.0).round() as i32, c.1.round() as i32 + 4, &t, 12.0, 0xffff_ffff, 40, font::W::Bold);
            }
        }
    }
}

/// The wide ribbon across a gap: wires across it, plugs along both edges.
fn draw_wide(cv: &mut Canvas, clip: Rect, xf: Xf, c: &crate::cables::Cable, ghost: bool, hot: bool) {
    let crate::cables::Cable::Wide { v, lo, hi, a0, a1 } = *c else { return };
    let rect = |l0: f64, l1: f64, b0: f64, b1: f64| {
        let (x0, y0, x1, y1) = if v { (b0, l0, b1, l1) } else { (l0, b0, l1, b1) };
        Rect::from_edges(x0.round() as i32, y0.round() as i32, x1.round() as i32, y1.round() as i32)
    };
    let a = |c: u32| if ghost { (c & 0x00ff_ffff) | 0xa000_0000 } else { c };
    cv.fill(clip, xf.r(rect(lo - 2.0, hi + 2.0, a0, a1)), a(if hot { argb(255, 58, 47, 98) } else { argb(255, 29, 24, 48) }));
    let s = xf.scale as f32;
    let mut t = lo + 1.5;
    let mut i = 0;
    while t <= hi - 1.0 {
        let c = if i == 0 { argb(255, 255, 93, 115) } else if i % 2 == 1 { argb(255, 220, 215, 242) } else { argb(255, 169, 163, 201) };
        let (p0, p1) = if v { ((a0, t), (a1, t)) } else { ((t, a0), (t, a1)) };
        cv.line(clip, (xf.fx(p0.0) as f32, xf.fy(p0.1) as f32), (xf.fx(p1.0) as f32, xf.fy(p1.1) as f32), 1.8 * s, a(c));
        t += 3.4;
        i += 1;
    }
    let ring = if hot { argb(255, 255, 93, 115) } else { crate::look::accent_light(0.2) };
    for e in [a0, a1] {
        let r = xf.r(rect(lo - 5.0, hi + 5.0, e - 2.5, e + 2.5));
        cv.rrect(clip, r, xf.len(2), argb(255, 27, 22, 40));
        cv.rrect_stroke(clip, r, xf.len(2), 1.3, ring & 0xff_ffff, 255, 255);
    }
}

/// The layout's millimetres → the card's pixels: `x = bx + mm * k`.
#[derive(Clone, Copy)]
struct PXf {
    k: f64,
    bx: f64,
    by: f64,
}

impl PXf {
    fn r(&self, p: [f64; 4]) -> Rect {
        let x0 = (self.bx + p[0] * self.k).round() as i32;
        let y0 = (self.by + p[1] * self.k).round() as i32;
        let x1 = (self.bx + (p[0] + p[2]) * self.k).round() as i32;
        let y1 = (self.by + (p[1] + p[3]) * self.k).round() as i32;
        Rect::from_edges(x0, y0, x1, y1)
    }

    fn mm(&self, x: f64, y: f64) -> (f64, f64) {
        ((x - self.bx) / self.k, (y - self.by) / self.k)
    }
}

/// Where a monitor dragged to `p` (mm) snaps: its edges onto the others' (within `tol` mm).
fn snap_plane(p: [f64; 4], others: &[[f64; 4]], tol: f64) -> [f64; 4] {
    let mut best = (tol, 0.0);
    let mut besty = (tol, 0.0);
    for o in others {
        for (mine, theirs) in [(p[0], o[0] + o[2]), (p[0] + p[2], o[0]), (p[0], o[0]), (p[0] + p[2], o[0] + o[2])] {
            let dx = theirs - mine;
            if dx.abs() < best.0 {
                best = (dx.abs(), dx);
            }
        }
        for (mine, theirs) in [(p[1], o[1]), (p[1] + p[3], o[1] + o[3]), (p[1], o[1] + o[3]), (p[1] + p[3], o[1])] {
            let dy = theirs - mine;
            if dy.abs() < besty.0 {
                besty = (dy.abs(), dy);
            }
        }
    }
    [p[0] + best.1, p[1] + besty.1, p[2], p[3]]
}

struct Row {
    name: String,
    /// Right of the name, in the accent (a slider's value).
    value: String,
    desc: Vec<String>,
    ctl: Ctl,
    card: Rect,
    /// The switch, the slider's bar, or the button.
    at: Rect,
}

struct Layout {
    nav: Vec<Rect>,
    rows: Vec<Row>,
    view: Rect,
    /// Content height (for scrolling).
    total: i32,
}

fn read_first(path: &str, key: &str) -> Option<String> {
    let t = std::fs::read_to_string(path).ok()?;
    let l = t.lines().find(|l| l.starts_with(key))?;
    Some(l.split_once(':')?.1.trim().to_string())
}

impl App {
    fn sound_dev(&self, input: bool) -> Option<crate::pulse::Device> {
        if input { self.audio.source() } else { self.audio.sink() }.cloned()
    }

    fn vol(&self, input: bool) -> f32 {
        let sl = if input { Sl::InVol } else { Sl::OutVol };
        if self.drag == Some(sl) {
            self.drag_val as f32
        } else {
            self.sound_dev(input).map_or(0, |d| d.percent()) as f32
        }
    }

    /// Sound: (re)connects and reads the state.
    fn sound_refresh(&mut self) {
        if self.pulse.is_none() {
            match crate::pulse::Pulse::connect("resc-desk settings").and_then(|mut p| p.subscribe().map(|_| p)) {
                Ok(p) => {
                    self.pulse = Some(p);
                    self.pulse_err = None;
                }
                Err(e) => {
                    self.pulse_err = Some(e.to_string());
                    self.audio = Default::default();
                    return;
                }
            }
        }
        match self.pulse.as_mut().unwrap().state() {
            Ok(a) => self.audio = a,
            Err(e) => {
                self.pulse = None;
                self.pulse_err = Some(e.to_string());
            }
        }
    }

    /// Sound: a change from elsewhere (keys, the tray, other apps). True if redrawn.
    fn sound_poll(&mut self) -> bool {
        let Some(p) = self.pulse.as_mut() else { return false };
        match p.drain() {
            Ok(true) => {
                let before = self.audio.clone();
                self.sound_refresh();
                before != self.audio
            }
            Ok(false) => false,
            Err(_) => {
                self.pulse = None;
                true
            }
        }
    }

    fn sound_op(&mut self, f: impl FnOnce(&mut crate::pulse::Pulse, &crate::pulse::Audio) -> std::io::Result<()>) {
        let a = self.audio.clone();
        if let Some(p) = self.pulse.as_mut() {
            if f(p, &a).is_err() {
                self.pulse = None;
            }
        }
        self.sound_refresh();
    }

    /// Wallpapers: the list, and a thread making the thumbnails.
    fn walls_start(&mut self) {
        if !self.walls.is_empty() {
            return;
        }
        let paths = crate::wallpaper::candidates(60);
        self.walls = std::iter::once(None).chain(paths.iter().cloned().map(Some)).map(|p| (p, None)).collect();
        self.walls[0].1 = Some(crate::wallpaper::builtin(TW, TH));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for (i, p) in paths.iter().enumerate() {
                let t = match crate::wallpaper::decode_file(p) {
                    Ok(img) => crate::wallpaper::thumb(&img, TW, TH),
                    Err(_) => vec![0xff20_1c2a; TW * TH],
                };
                if tx.send((i + 1, t)).is_err() {
                    return;
                }
            }
        });
        self.thumbs = Some(rx);
    }

    /// Thumbnails that came in. True if any.
    /// Starts `job` on a thread; its answer becomes the update's state.
    fn upd_start(&mut self, busy: &'static str, job: impl FnOnce() -> Upd + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
        self.upd = Upd::Busy(busy);
        self.upd_rx = Some(rx);
    }

    /// The button: check, install, or restart, depending on where the update is.
    fn upd_press(&mut self) {
        match &self.upd {
            Upd::Busy(_) => {}
            Upd::Newer(r) => {
                let r = r.clone();
                self.upd_start("Скачиваю и проверяю…", move || match crate::update::install(&r) {
                    Ok(_) => Upd::Installed(r.tag.clone()),
                    Err(e) => Upd::Failed(e),
                });
            }
            Upd::Installed(_) => send("restart"),
            _ => self.upd_start("Проверяю…", || match crate::update::check() {
                Ok(Some(r)) => Upd::Newer(r),
                Ok(None) => Upd::UpToDate,
                Err(e) => Upd::Failed(e),
            }),
        }
    }

    fn upd_poll(&mut self) -> bool {
        let Some(rx) = &self.upd_rx else { return false };
        match rx.try_recv() {
            Ok(u) => {
                self.upd = u;
                self.upd_rx = None;
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(_) => {
                self.upd = Upd::Failed("проверка оборвалась".into());
                self.upd_rx = None;
                true
            }
        }
    }

    fn walls_poll(&mut self) -> bool {
        let Some(rx) = &self.thumbs else { return false };
        let mut any = false;
        loop {
            match rx.try_recv() {
                Ok((i, t)) => {
                    if let Some(w) = self.walls.get_mut(i) {
                        w.1 = Some(t);
                        any = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.thumbs = None;
                    break;
                }
            }
        }
        any
    }

    /// The tiles' grid in a card `w` wide: columns, tile width and height.
    fn wall_grid(&self, w: i32) -> (i32, i32, i32) {
        let inner = w - 2 * CARD_PAD;
        let cols = ((inner + TILE_GAP) / (170 + TILE_GAP)).max(2);
        let tw = (inner - (cols - 1) * TILE_GAP) / cols;
        (cols, tw, tw * 9 / 16)
    }

    fn wall_tiles(&self, at: Rect) -> Vec<Rect> {
        let (cols, tw, th) = self.wall_grid(at.w + 2 * CARD_PAD);
        (0..self.walls.len() as i32)
            .map(|i| Rect::new(at.x + (i % cols) * (tw + TILE_GAP), at.y + (i / cols) * (th + TILE_LABEL + TILE_GAP), tw, th))
            .collect()
    }

    /// The option chosen now.
    fn choice(&self, ch: Ch) -> usize {
        let mon = self.sel_mon();
        match ch {
            Ch::Launch => self.m.anim_launch,
            Ch::Close => self.m.anim_close,
            Ch::Place => match self.app_index().filter(|_| self.app_mode) {
                Some(a) => FIXED_PLACES + a,
                None => self.place.min(FIXED_PLACES - 1),
            },
            Ch::App => self.app_index().unwrap_or(0),
            Ch::Project => self.m.project,
            Ch::Mon => self.m.mons.iter().position(|m| m.name == self.mon).unwrap_or(0),
            Ch::Res => mon.and_then(|m| self.sizes().iter().position(|s| *s == (m.w, m.h))).unwrap_or(0),
            Ch::Hz => mon.and_then(|m| self.rates().iter().position(|r| *r == m.mhz)).unwrap_or(0),
            Ch::Rot => mon.map_or(0, |m| (m.rot / 90) as usize),
            Ch::MBtn => self.mbtn,
            Ch::MLayer => self.mlayer,
            Ch::WallMon => self.wall_mon.min(self.m.mons.len()),
            Ch::Band => self.hs_want.2 as usize,
            Ch::LcdMode => self.lcd.mode_idx(),
            Ch::LcdLayout => crate::minipanel::LAYOUTS.iter().position(|(k, _)| *k == self.lcd.layout).unwrap_or(0),
            Ch::LcdVis => crate::minipanel::VIS.iter().position(|k| *k == self.lcd.visualizer).unwrap_or(0),
            Ch::LcdFit => crate::minipanel::FITS.iter().position(|(k, _)| *k == self.lcd.fit).unwrap_or(0),
            Ch::LcdFps => crate::minipanel::FPS.iter().position(|f| *f == self.lcd.fps).unwrap_or(0),
            Ch::LcdRot => crate::minipanel::ROTS.iter().position(|r| *r == self.lcd.rotation).unwrap_or(2),
            Ch::MAct => {
                let cur = self.mbind(self.mbtn, self.mlayer);
                MOUSE_ACTS.iter().position(|(_, s)| *s == cur).unwrap_or(MOUSE_ACTS.len())
            }
        }
    }

    /// The mouse's picture in `at`: its square (logical), the scale of its units, and each
    /// label: the part, its rect, where its leader starts and ends.
    fn mpic_geom(at: Rect) -> (Rect, f32, Vec<(usize, Rect, (f32, f32), (f32, f32))>) {
        use crate::mousepic as mp;
        let k = PIC_H as f32 / mp::H;
        let sq = Rect::new(at.x + (at.w - PIC_H) / 2, at.y, PIC_H, PIC_H);
        let ox = sq.x as f32 + (PIC_H as f32 - mp::W * k) / 2.0;
        let mut v = Vec::new();
        for left in [true, false] {
            // The mouse's own edge on that side (picture units), and the labels beyond it.
            let edge = if left { 40.0 } else { 232.0 };
            for (i, ly) in mp::label_ys(left, PIC_GAP) {
                let p = &mp::PARTS[i];
                let y = sq.y as f32 + ly * k;
                let ex = ox + edge * k;
                let r = if left {
                    Rect::new((ex as i32 - 14 - PIC_LABEL_W).max(at.x), y as i32 - 17, PIC_LABEL_W, 36)
                } else {
                    Rect::new((ex as i32 + 14).min(at.x1() - PIC_LABEL_W), y as i32 - 17, PIC_LABEL_W, 36)
                };
                let start = (if left { r.x1() as f32 + 4.0 } else { r.x as f32 - 4.0 }, y);
                let end = (ox + p.anchor.0 * k, sq.y as f32 + p.anchor.1 * k);
                v.push((i, r, start, end));
            }
        }
        (sq, k, v)
    }

    /// A click on the mouse's picture: the part under it (or whose label it is) chosen.
    fn mpic_press(&mut self, at: Rect, x: f64, y: f64) {
        use crate::mousepic as mp;
        let (sq, k, labels) = Self::mpic_geom(at);
        let ox = sq.x as f32 + (PIC_H as f32 - mp::W * k) / 2.0;
        let part = labels
            .iter()
            .find(|(_, r, _, _)| r.contains(x, y))
            .map(|(i, ..)| &mp::PARTS[*i])
            .or_else(|| mp::hit((x as f32 - ox) / k, (y as f32 - sq.y as f32) / k));
        if let Some(b) = part.and_then(|p| p.bind).and_then(|n| crate::mousebind::BUTTONS.iter().position(|b| b.0 == n)) {
            self.mbtn = b;
            self.medit_on = None;
        }
    }

    /// Enter in a field: «Своё действие» goes to the chosen button and layer; the hotspot's
    /// name or password to its profile.
    fn medit_apply(&mut self) {
        match self.medit_on {
            Some(Fld::HsName) => {
                let t = self.medit.text().trim().to_string();
                if t.is_empty() || t.len() > 32 {
                    self.medit_err = Some("имя сети — от 1 до 32 байт".into());
                    return;
                }
                self.hs_want.0 = t;
                self.medit_on = None;
                self.medit_err = None;
                self.hs_apply(None);
                return;
            }
            Some(Fld::HsPass) => {
                let t = self.medit.text().to_string();
                if t.len() < 8 || t.len() > 63 {
                    self.medit_err = Some("пароль — от 8 до 63 символов".into());
                    return;
                }
                self.hs_want.1 = t;
                self.medit_on = None;
                self.medit_err = None;
                self.hs_apply(None);
                return;
            }
            _ => {}
        }
        let text = self.medit.text().trim().to_string();
        let act = crate::mousebind::Act::parse(&text);
        if act == crate::mousebind::Act::Default && !text.is_empty() && text != "default" {
            self.medit_err = Some(text);
            return;
        }
        let Some(b) = crate::mousebind::BUTTONS.get(self.mbtn) else { return };
        send(&format!("mouse-bind {} {} {}", b.0, self.mlayer, act.spec()));
        self.medit_on = None;
        self.medit_err = None;
        self.refresh();
    }

    // ------------------------------------------------------------------ the hotspot

    /// Reads the hotspot from NetworkManager; the first time, what it will be made with.
    fn hs_refresh(&mut self) {
        self.hs_read = sys::now_ns();
        match crate::dbus::Bus::system().and_then(|mut b| crate::net::hotspot(&mut b)) {
            Ok(h) => {
                if self.hs.is_none() {
                    self.hs_err = None;
                    let psk = if h.psk.is_empty() { random_password() } else { h.psk.clone() };
                    // Not made yet: 5 GHz (what VR over the air wants).
                    self.hs_want = (h.ssid.clone(), psk, h.band5 || h.profile.is_none());
                }
                // Turned on: up, or given up on (NetworkManager failed it, or it hangs).
                if let Some((t, band5)) = self.hs_start {
                    let late = sys::now_ns().saturating_sub(t) > 15_000_000_000;
                    match &h.active {
                        Some((_, 2)) => self.hs_start = None,
                        Some(_) if !late => {}
                        _ => {
                            self.hs_start = None;
                            if h.active.is_some() {
                                let (ssid, psk, b5) = self.hs_want.clone();
                                let _ = crate::dbus::Bus::system().and_then(|mut b| crate::net::set_hotspot(&mut b, &ssid, &psk, b5, false));
                            }
                            let _ = band5;
                            self.hs_err = Some(match crate::net::hotspot_missing() {
                                Some(m) => m.into(),
                                None => "Не включился. Подробности: journalctl -u NetworkManager".into(),
                            });
                            self.hs = Some(h);
                            self.hs_refresh();
                            return;
                        }
                    }
                }
                self.hs = Some(h);
            }
            Err(e) => {
                self.hs = None;
                self.hs_err = Some(format!("NetworkManager не отвечает: {e}"));
            }
        }
    }

    /// The profile made or changed to `hs_want`, and turned on or off (`on`; None: as it is).
    fn hs_apply(&mut self, on: Option<bool>) {
        let up = on.unwrap_or_else(|| self.hs.as_ref().is_some_and(|h| h.active.is_some()));
        let (ssid, psk, band5) = self.hs_want.clone();
        if up && psk.len() < 8 {
            self.hs_err = Some("Пароль — не короче 8 символов".into());
            return;
        }
        if let Some(m) = crate::net::hotspot_missing().filter(|_| up) {
            self.hs_err = Some(m.into());
            return;
        }
        let was = self.hs.as_ref().is_some_and(|h| h.active.is_some());
        self.hs_start = (up && (!was || on.is_none())).then(|| (sys::now_ns(), band5));
        self.hs_err = match crate::dbus::Bus::system().and_then(|mut b| crate::net::set_hotspot(&mut b, &ssid, &psk, band5, up)) {
            Ok(()) => None,
            Err(e) => Some(format!("Не получилось: {e}")),
        };
        self.hs_refresh();
    }

    /// A key while typing in «Своё действие». True: taken.
    fn medit_key(&mut self, k: u32, mods: crate::textedit::Mods, win: &mut crate::client::Window) -> bool {
        if self.medit_on.is_none() {
            return false;
        }
        match k {
            28 | 96 => self.medit_apply(),
            1 => {
                self.medit_on = None;
                self.medit_err = None;
            }
            _ => match self.medit.key(k, mods) {
                crate::textedit::Act::Paste => {
                    if let Some(t) = win.clipboard() {
                        self.medit.insert(t.lines().next().unwrap_or(""));
                    }
                }
                crate::textedit::Act::Copy(t) | crate::textedit::Act::Cut(t) => win.set_clipboard(&t),
                _ => {}
            },
        }
        true
    }

    /// What mouse button `b` does in `layer` («default» when nothing is set).
    fn mbind(&self, b: usize, layer: usize) -> String {
        let name = crate::mousebind::BUTTONS.get(b).map_or("", |x| x.0);
        self.m.mbinds.iter().find(|(n, l, _)| n == name && *l as usize == layer).map_or("default".to_string(), |x| x.2.clone())
    }

    /// An action's label (the preset's, or the action as written).
    fn mact_label(spec: &str) -> String {
        MOUSE_ACTS.iter().find(|(_, s)| *s == spec).map_or_else(|| format!("Своё: {spec}"), |(l, _)| l.to_string())
    }

    /// The options of `ch`.
    fn opts(&self, ch: Ch) -> Vec<String> {
        let st = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
        match ch {
            Ch::Launch => st(&["Из кнопки на панели задач", "Из значка, по которому кликнули"]),
            Ch::Close => st(&["Втягивается в кнопку, кнопка лопается", "Сжимается в каплю и испаряется", "Втягивается в ✕"]),
            // The desk's places, then every program (a list that drops down).
            Ch::Place => self.m.places.iter().take(FIXED_PLACES).map(|p| p.1.clone()).chain(self.opts(Ch::App)).collect(),
            Ch::App => self.m.wins.iter().map(|w| format!("{}{}", w.name, if w.own || self.app_key_idx(&w.id).is_some() { "  ·  настроено" } else { "" })).collect(),
            Ch::Project => crate::monitors::PROJECTS.iter().map(|p| p.name().to_string()).collect(),
            Ch::Mon => self
                .m
                .mons
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    let state = match (&m.mirror, m.on) {
                        (Some(s), _) => format!(" · копия {s}"),
                        (None, false) => " · выключен".to_string(),
                        _ if m.primary => " · основной".to_string(),
                        _ => String::new(),
                    };
                    format!("{}  {}  ·  {}×{}{state}", i + 1, m.name, m.w, m.h)
                })
                .collect(),
            Ch::Res => self.sizes().iter().map(|(w, h)| format!("{w} × {h}")).collect(),
            Ch::Hz => self.rates().into_iter().map(hz_name).collect(),
            Ch::Rot => st(&ROTATIONS),
            Ch::WallMon => std::iter::once("Все мониторы — одна картинка на все сразу".to_string())
                .chain(self.m.mons.iter().enumerate().map(|(i, m)| {
                    let own = if self.m.wallpapers.iter().any(|(o, _)| *o == m.name) { "  ·  своя картинка" } else { "" };
                    format!("{}  {}  ·  {}×{}{own}", i + 1, m.name, m.w, m.h)
                }))
                .collect(),
            Ch::MBtn => crate::mousebind::BUTTONS
                .iter()
                .enumerate()
                .map(|(i, (_, _, label))| {
                    let (a, b) = (self.mbind(i, 0), self.mbind(i, 1));
                    let mut s = label.to_string();
                    if a != "default" {
                        s.push_str(&format!("  ·  {}", Self::mact_label(&a)));
                    }
                    if b != "default" {
                        s.push_str(&format!("  ·  G-Shift: {}", Self::mact_label(&b)));
                    }
                    s
                })
                .collect(),
            Ch::MLayer => st(&["Обычно", "Пока зажата кнопка G-Shift"]),
            Ch::Band => st(&BANDS),
            Ch::LcdMode => crate::minipanel::MODES.iter().map(|(_, l)| l.to_string()).collect(),
            Ch::LcdLayout => crate::minipanel::LAYOUTS.iter().map(|(_, l)| l.to_string()).collect(),
            Ch::LcdVis => crate::minipanel::VIS
                .iter()
                .map(|v| {
                    let mut c = v.chars();
                    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
                })
                .collect(),
            Ch::LcdFit => crate::minipanel::FITS.iter().map(|(_, l)| l.to_string()).collect(),
            Ch::LcdFps => crate::minipanel::FPS.iter().map(|f| format!("{f} кадров/с")).collect(),
            Ch::LcdRot => st(&["0°", "90°", "180°", "270°"]),
            Ch::MAct => {
                let mut v: Vec<String> = MOUSE_ACTS.iter().map(|(l, _)| l.to_string()).collect();
                let cur = self.mbind(self.mbtn, self.mlayer);
                if !MOUSE_ACTS.iter().any(|(_, s)| *s == cur) {
                    v.push(Self::mact_label(&cur));
                }
                v
            }
        }
    }

    /// The monitor the page sets.
    /// «Обои»: the monitor whose own picture the tiles set (None: all of them).
    fn wall_out(&self) -> Option<&str> {
        self.wall_mon.checked_sub(1).and_then(|i| self.m.mons.get(i)).map(|m| m.name.as_str())
    }

    /// The picture the chosen monitor (or all of them) shows: its own, or the common one.
    fn wall_shown(&self) -> Option<String> {
        match self.wall_out() {
            Some(o) => self.m.wallpapers.iter().find(|(n, _)| n == o).map(|(_, p)| Some(p.clone())).unwrap_or_else(|| self.m.wallpaper.clone()),
            None => self.m.wallpaper.clone(),
        }
    }

    fn sel_mon(&self) -> Option<&Mon> {
        self.m.mons.iter().find(|m| m.name == self.mon).or(self.m.mons.first())
    }

    /// Its sizes, largest first (ten at most, and the one it has).
    fn sizes(&self) -> Vec<(i32, i32)> {
        let Some(m) = self.sel_mon() else { return Vec::new() };
        let mut v: Vec<(i32, i32)> = Vec::new();
        for (w, h, _) in &m.modes {
            if !v.contains(&(*w, *h)) {
                v.push((*w, *h));
            }
        }
        v.sort_by_key(|(w, h)| std::cmp::Reverse((*w as i64 * *h as i64, *w)));
        v.truncate(10);
        if !v.contains(&(m.w, m.h)) {
            v.push((m.w, m.h));
        }
        v
    }

    /// Its refresh rates at its size, highest first.
    fn rates(&self) -> Vec<i32> {
        let Some(m) = self.sel_mon() else { return Vec::new() };
        let mut v: Vec<i32> = m.modes.iter().filter(|x| (x.0, x.1) == (m.w, m.h)).map(|x| x.2).collect();
        if !v.contains(&m.mhz) {
            v.push(m.mhz);
        }
        v.sort_by_key(|r| std::cmp::Reverse(*r));
        v.dedup();
        v
    }

    /// Sends a `monitor NAME ...` setting for the chosen monitor; reads the state again.
    fn mon_cmd(&mut self, what: &str) {
        let Some(name) = self.sel_mon().map(|m| m.name.clone()) else { return };
        send(&format!("monitor {name} {what}"));
        self.refresh();
    }

    /// The monitors on the map as cables.rs sees them.
    fn map_screens(&self, px: &PXf) -> Vec<crate::cables::Q> {
        self.m.outputs.iter().map(|o| {
            let r = px.r(o.plane).inflate(-2);
            crate::cables::Q { x: r.x as f64, y: r.y as f64, w: r.w as f64, h: r.h as f64 }
        }).collect()
    }

    /// The passages laid out on the map (by index in `m.links`), and the lanes they take.
    fn cables(&self, px: &PXf) -> (Vec<Option<crate::cables::Cable>>, usize) {
        let qs = self.map_screens(px);
        let at = |n: &str| self.m.outputs.iter().position(|o| o.name == n);
        let links: Vec<(usize, crate::layout::Side, usize)> = self.m.links.iter().map(|(a, s, b)| (at(a).unwrap_or(usize::MAX), *s, at(b).unwrap_or(usize::MAX))).collect();
        let lrs: Vec<Rect> = self.m.outputs.iter().map(|o| o.lr).collect();
        crate::cables::plan(&qs, &links, &|i, s| crate::layout::free_parts(&lrs, i, s))
    }

    /// The passage under (x, y) on the map, or whose remove button is there.
    fn cable_at(&self, px: &PXf, x: f64, y: f64) -> Option<usize> {
        let (cs, _) = self.cables(px);
        cs.iter().enumerate().find_map(|(i, c)| {
            let c = c.as_ref()?;
            let b = crate::cables::x_spot(c);
            ((b.0 - x).hypot(b.1 - y) <= UNLINK_R + 2.0 || crate::cables::under(c, x, y)).then_some(i)
        })
    }

    /// The knob under (x, y) on the layout: the monitor and its edge. Only on the monitor
    /// the pointer is over (or right at its edge).
    fn knob_at(&self, px: &PXf, x: f64, y: f64) -> Option<(usize, crate::layout::Side)> {
        let i = self.knob_owner(px, x, y)?;
        let r = px.r(self.m.outputs[i].plane).inflate(-2);
        let dist = |s: crate::layout::Side| {
            let k = knob(r, s);
            (k.0 - x).hypot(k.1 - y)
        };
        crate::layout::Side::ALL.into_iter().filter(|s| dist(*s) <= KNOB_HIT).min_by(|a, b| dist(*a).total_cmp(&dist(*b))).map(|s| (i, s))
    }

    /// The monitor whose knobs show for the pointer at (x, y): the one it is on, else the
    /// one it is just outside of.
    fn knob_owner(&self, px: &PXf, x: f64, y: f64) -> Option<usize> {
        let os = &self.m.outputs;
        os.iter().rposition(|o| px.r(o.plane).contains(x, y)).or_else(|| os.iter().rposition(|o| px.r(o.plane).inflate(-2).inflate(KNOB_HIT as i32).contains(x, y)))
    }

    /// The layout's scale: every monitor fits the card, with room round them for the cables
    /// laid round the screens (counted at a first fit).
    fn plane_xf(&self, at: Rect) -> PXf {
        if let Some(d) = self.pdrag {
            return d.px;
        }
        if let Some(d) = self.ldrag {
            return d.px;
        }
        let first = self.plane_fit(at, 0.0);
        if self.m.links.is_empty() {
            return first;
        }
        let (cs, lanes) = self.cables(&first);
        let stubs = cs.iter().any(|c| matches!(c, Some(crate::cables::Cable::Stub { .. })));
        let room = (if lanes > 0 { 14.0 + lanes as f64 * crate::cables::GAP } else { 0.0 }).max(if stubs { 62.0 } else { 0.0 });
        if room == 0.0 {
            return first;
        }
        self.plane_fit(at, room)
    }

    fn plane_fit(&self, at: Rect, room: f64) -> PXf {
        let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for o in &self.m.outputs {
            b = (b.0.min(o.plane[0]), b.1.min(o.plane[1]), b.2.max(o.plane[0] + o.plane[2]), b.3.max(o.plane[1] + o.plane[3]));
        }
        if b.0 == f64::MAX {
            return PXf { k: 1.0, bx: at.x as f64, by: at.y as f64 };
        }
        // Room around them for dragging one aside, and for cables laid round them.
        let (bw, bh) = ((b.2 - b.0).max(1.0), (b.3 - b.1).max(1.0));
        let k = ((at.w as f64 - 32.0 - 2.0 * room) / (bw * 1.08)).min((at.h as f64 - 24.0 - 2.0 * room) / (bh * 1.08)).max(0.01);
        PXf { k, bx: at.x as f64 + (at.w as f64 - bw * k) / 2.0 - b.0 * k, by: at.y as f64 + (at.h as f64 - bh * k) / 2.0 - b.1 * k }
    }

    /// The chosen glass place's value `i` (0 dim, 1 blur, 2 edge), the dragged one live.
    fn pval(&self, i: usize) -> f32 {
        let sl = [Sl::PDim, Sl::PBlur, Sl::PBezel, Sl::PRadius][i];
        if self.drag == Some(sl) {
            self.drag_val as f32
        } else {
            self.pstored(i)
        }
    }

    /// The chosen place's (or app's) value `i` (0 dim, 1 blur, 2 edge, 3 corners) as the
    /// compositor has it.
    fn pstored(&self, i: usize) -> f32 {
        if self.app_mode {
            let Some(a) = self.app_index() else { return 0.0 };
            if i == 3 {
                return self.m.wins[a].radius;
            }
            return self.app_vals(a)[i];
        }
        self.m.places.get(self.place).and_then(|p| p.2.get(i).copied()).unwrap_or(0.0)
    }

    /// The chosen app's row in `m.wins`: the one picked, else the first.
    fn app_index(&self) -> Option<usize> {
        if self.m.wins.is_empty() {
            return None;
        }
        Some(self.m.wins.iter().position(|w| w.id == self.app_sel).unwrap_or(0))
    }

    /// App `id`'s own glass place (`app:ID`) in `m.places`, if it has one.
    fn app_key_idx(&self, id: &str) -> Option<usize> {
        self.m.places.iter().position(|p| p.0.strip_prefix("app:") == Some(id))
    }

    /// The glass of app `a` (`m.wins`): its own place's, else «Окна»'s.
    fn app_vals(&self, a: usize) -> [f32; 3] {
        let id = &self.m.wins[a].id;
        match self.app_key_idx(id) {
            Some(i) => self.m.places[i].2,
            None => self.m.places.get(FIXED_PLACES - 1).map_or([0.62, 70.0, 8.0], |p| p.2),
        }
    }

    /// Tells the compositor the chosen place's glass, `i` being `v` now.
    fn send_place(&mut self, i: usize, v: f32) {
        if self.app_mode {
            let Some(a) = self.app_index() else { return };
            if i == 3 {
                self.m.wins[a].radius = v;
                self.m.wins[a].own = true;
                self.send_win(a);
                return;
            }
            let id = self.m.wins[a].id.clone();
            let mut vals = self.app_vals(a);
            vals[i] = v;
            match self.app_key_idx(&id) {
                Some(k) => self.m.places[k].2 = vals,
                None => self.m.places.push((format!("app:{id}"), self.m.wins[a].name.clone(), vals)),
            }
            let [dim, blur, bezel] = vals;
            send(&format!("glass-place app:{id} {dim} {blur} {bezel}"));
            return;
        }
        let Some(p) = self.m.places.get_mut(self.place) else { return };
        if i >= 3 {
            return;
        }
        p.2[i] = v;
        let [dim, blur, bezel] = p.2;
        send(&format!("glass-place {} {dim} {blur} {bezel}", p.0));
    }

    /// Tells the compositor app `a`'s window as the page has it.
    fn send_win(&self, a: usize) {
        let w = &self.m.wins[a];
        send(&format!("glass-window {} {} {}", w.id, if w.on { "on" } else { "off" }, w.radius));
    }

    /// The rows of `ch` shown now (indices into `opts`): «Приложение» shows only the chosen
    /// one until it is dropped down.
    fn shown(&self, ch: Ch) -> Vec<usize> {
        let n = self.opts(ch).len();
        if Self::drops(ch) && self.ch_open != Some(ch) {
            return if n == 0 { Vec::new() } else { vec![self.choice(ch).min(n - 1)] };
        }
        if matches!(ch, Ch::Place | Ch::App) && !self.app_open {
            return if n == 0 { Vec::new() } else { vec![self.choice(ch).min(n - 1)] };
        }
        (0..n).collect()
    }

    fn devices(&self, input: bool) -> &[crate::pulse::Device] {
        if input { &self.audio.sources } else { &self.audio.sinks }
    }

    /// Bluetooth devices: paired (`others` false) or found nearby.
    fn bt_devs(&self, others: bool) -> Vec<crate::bt::Dev> {
        self.bt.as_ref().map_or(Vec::new(), |b| b.state.devices.iter().filter(|d| d.paired != others).cloned().collect())
    }

    /// The choices shown as a list that drops down: closed, only the chosen option.
    fn drops(ch: Ch) -> bool {
        matches!(ch, Ch::LcdMode | Ch::LcdLayout | Ch::LcdVis | Ch::LcdFit | Ch::LcdFps | Ch::LcdRot)
    }

    /// «Мини-экран»: option `i` of `ch` picked.
    fn lcd_choose(&mut self, ch: Ch, i: usize) {
        use crate::minipanel as mp;
        match ch {
            Ch::LcdMode => {
                let cur = self.lcd.clone();
                self.lcd_apply(|| mp::set_mode(&cur, i));
            }
            Ch::LcdLayout => self.lcd_apply(|| mp::set_str("layout", mp::LAYOUTS[i].0)),
            Ch::LcdVis => self.lcd_apply(|| mp::set_str("visualizer", mp::VIS[i])),
            Ch::LcdFit => self.lcd_apply(|| mp::set_str("fit", mp::FITS[i].0)),
            Ch::LcdFps => self.lcd_apply(|| mp::set_num("fps", mp::FPS[i])),
            Ch::LcdRot => self.lcd_apply(|| mp::set_num("rotation", mp::ROTS[i])),
            _ => {}
        }
    }

    fn lcd_bri(&self) -> i32 {
        if self.drag == Some(Sl::LcdBri) { self.drag_val.round() as i32 } else { self.lcd.brightness }
    }

    /// Writes a «Мини-экран» setting and reads the config back.
    fn lcd_apply(&mut self, f: impl FnOnce() -> Result<(), String>) {
        self.lcd_err = f().err();
        self.lcd = crate::minipanel::read();
    }

    /// «Подсветка»: the shows and which one plays, read again.
    fn shows_refresh(&mut self) {
        self.shows = crate::minipanel::shows();
        self.show_on = crate::minipanel::show_running();
        self.lights_left = crate::minipanel::lights_left();
        self.show_read = sys::now_ns();
    }

    fn ui_scale(&self) -> f64 {
        if self.drag == Some(Sl::UiScale) { self.drag_val } else { self.m.ui_scale }
    }

    fn blur(&self) -> f32 {
        if self.drag == Some(Sl::Blur) { self.drag_val as f32 } else { self.m.blur }
    }

    fn bezel(&self) -> f32 {
        if self.drag == Some(Sl::Bezel) { self.drag_val as f32 } else { self.m.bezel }
    }

    fn win_bezel(&self) -> f32 {
        if self.drag == Some(Sl::WinBezel) { self.drag_val as f32 } else { self.m.win_bezel }
    }

    /// Where a slider's knob belongs, 0..1.
    fn slider_k(&self, sl: Sl) -> f32 {
        match sl {
            Sl::Blur => self.blur() / self.m.max_blur.max(1.0),
            Sl::Bezel => self.bezel() / self.m.max_bezel.max(1.0),
            Sl::WinBezel => self.win_bezel() / self.m.max_bezel.max(1.0),
            Sl::UiScale => ((self.ui_scale() - UI_MIN) / (UI_MAX - UI_MIN)) as f32,
            Sl::OutVol | Sl::InVol => self.vol(sl == Sl::InVol) / crate::pulse::MAX_PERCENT as f32,
            Sl::PDim => self.pval(0) / crate::look::MAX_DIM,
            Sl::PBlur => self.pval(1) / crate::look::MAX_BLUR,
            Sl::PBezel => self.pval(2) / crate::look::MAX_BEZEL,
            Sl::PRadius => self.pval(3) / crate::look::MAX_RADIUS,
            Sl::LcdBri => self.lcd_bri() as f32 / 100.0,
        }
        .clamp(0.0, 1.0)
    }

    /// Points every spring at what the state says now.
    fn sync_anims(&mut self) {
        self.anims.drive(AK::Switch(Sw::Frost), on(self.m.frosted), SPR_SWITCH);
        self.anims.drive(AK::Switch(Sw::Glue), on(self.m.glue), SPR_SWITCH);
        let mon = self.sel_mon().cloned().unwrap_or_default();
        for (sw, v) in [(Sw::Primary, mon.primary), (Sw::MonOn, mon.on), (Sw::Vrr, mon.vrr), (Sw::Hdr, mon.hdr), (Sw::TbAll, self.m.taskbar_all), (Sw::TbAuto, self.m.taskbar_autohide), (Sw::TbDesk, self.m.taskbar_keep_desktop), (Sw::Live, self.m.live), (Sw::LivePic, self.m.live_pic), (Sw::Sounds, self.m.sounds), (Sw::AnimSlow, self.m.anim_slow), (Sw::Anims, self.m.anims)] {
            self.anims.drive(AK::Switch(sw), on(v), SPR_SWITCH);
        }
        let app_on = self.app_index().map_or(false, |a| self.m.wins[a].on);
        self.anims.drive(AK::Switch(Sw::AppGlass), on(app_on), SPR_SWITCH);
        let hs_on = self.hs.as_ref().map_or(false, |h| h.active.is_some());
        self.anims.drive(AK::Switch(Sw::Hotspot), on(hs_on), SPR_SWITCH);
        let bt_on = self.bt.as_ref().map_or(false, |b| b.state.powered);
        self.anims.drive(AK::Switch(Sw::BtPower), on(bt_on), SPR_SWITCH);
        for (sw, input) in [(Sw::OutMute, false), (Sw::InMute, true)] {
            let muted = self.sound_dev(input).map_or(false, |d| d.mute);
            self.anims.drive(AK::Switch(sw), on(muted), SPR_SWITCH);
        }
        self.anims.drive(AK::Switch(Sw::LcdOverlay), on(self.lcd.overlay), SPR_SWITCH);
        for sl in [Sl::Blur, Sl::Bezel, Sl::WinBezel, Sl::UiScale, Sl::OutVol, Sl::InVol, Sl::PDim, Sl::PBlur, Sl::PBezel, Sl::PRadius, Sl::LcdBri] {
            let k = self.slider_k(sl);
            self.anims.drive(AK::Slider(sl), k, if self.drag == Some(sl) { SPR_DRAG } else { SPR_SLIDE });
        }
        let pi = PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0);
        for i in 0..PAGES.len() {
            self.anims.drive(AK::NavHot(i), on(self.hot == Some(i) && i != pi), SPR_HOVER);
        }
        if self.nav.left.target != pi as f32 {
            self.nav.go(pi as f32);
        }
        self.anims.drive(AK::Btn, on(self.hot == Some(100)), SPR_HOVER);
        let l = self.layout();
        let under = |r: Rect, ptr: Option<(f64, f64)>| ptr.map_or(false, |(x, y)| r.contains(x, y) && l.view.contains(x, y));
        for ch in ALL_CH {
            let Some(row) = l.rows.iter().find(|r| r.ctl == Ctl::Choice(ch)) else { continue };
            let hots: Vec<bool> = (0..self.shown(ch).len()).map(|i| under(dev_rect(row.at, i), self.ptr)).collect();
            for (i, hot) in hots.into_iter().enumerate() {
                self.anims.drive(AK::ChHot(ch, i), on(hot), SPR_HOVER);
            }
            let sel = self.choice(ch);
            let cur = self.shown(ch).iter().position(|&i| i == sel).unwrap_or(0) as f32;
            match self.chs[ch.idx()].as_mut() {
                Some(d) if d.left.target != cur => d.go(cur),
                Some(_) => {}
                None => self.chs[ch.idx()] = Some(Drop::at(cur)),
            }
        }
        match self.page {
            Page::Wallpaper => {
                let Some(row) = l.rows.iter().find(|r| r.ctl == Ctl::Walls) else { return };
                let tiles = self.wall_tiles(row.at);
                let shown = self.wall_shown();
                let states: Vec<(bool, bool)> = tiles.iter().zip(&self.walls).map(|(t, (p, _))| (under(*t, self.ptr), *p == shown)).collect();
                for (i, (hot, sel)) in states.into_iter().enumerate() {
                    self.anims.drive(AK::WallHot(i), on(hot), SPR_HOVER);
                    self.anims.drive(AK::WallSel(i), on(sel), SPR_SEL);
                }
            }
            Page::Sound => {
                for input in [false, true] {
                    let Some(row) = l.rows.iter().find(|r| r.ctl == Ctl::Devices(input)) else { continue };
                    let cur = self.sound_dev(input).map(|d| d.name);
                    let devs = self.devices(input);
                    let hots: Vec<bool> = (0..devs.len()).map(|i| under(dev_rect(row.at, i), self.ptr)).collect();
                    let ci = devs.iter().position(|d| Some(&d.name) == cur.as_ref());
                    for (i, hot) in hots.into_iter().enumerate() {
                        self.anims.drive(AK::DevHot(input, i), on(hot), SPR_HOVER);
                    }
                    let slot = &mut self.devs[input as usize];
                    match (ci, slot.as_mut()) {
                        (Some(ci), Some(d)) if d.left.target != ci as f32 => d.go(ci as f32),
                        (Some(ci), None) => *slot = Some(Drop::at(ci as f32)),
                        (None, _) => *slot = None,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// Advances everything by `dt`; true while anything moves.
    fn step_anims(&mut self, dt: f32) -> bool {
        let mut any = self.anims.step(dt);
        any |= self.nav.step(dt);
        for d in self.devs.iter_mut().chain(self.chs.iter_mut()).flatten() {
            any |= d.step(dt);
        }
        any |= self.page_t.step(dt);
        any |= self.scroll.step(dt);
        any
    }

    fn animating(&self) -> bool {
        self.anims.moving() || self.nav.moving() || self.devs.iter().chain(self.chs.iter()).flatten().any(|d| d.moving()) || self.page_t.moving() || self.scroll.moving()
    }

    /// (name, value, description, control) of every card on the page.
    fn rows_of(&self) -> Vec<(String, String, String, Ctl)> {
        let m = &self.m;
        let mut v = Vec::new();
        if let Some(e) = &m.error {
            v.push(("Нет связи с resc-desk".into(), String::new(), e.clone(), Ctl::None));
            return v;
        }
        match self.page {
            Page::Look => {
                v.push((
                    "Размытие стекла".into(),
                    String::new(),
                    "Матовое стекло на панели задач, в меню и окнах оболочки. Выключите — останется прозрачное стекло, которое только преломляет край".into(),
                    Ctl::Switch(Sw::Frost),
                ));
                if m.frosted {
                    v.push(("Сила размытия".into(), format!("{:.0}px", self.blur()), String::new(), Ctl::Slider(Sl::Blur)));
                }
                v.push((
                    "Край стекла панелей".into(),
                    format!("{:.0}px", self.bezel()),
                    "Полоса вдоль края панели задач и меню, где стекло скругляется и преломляет то, что под ним".into(),
                    Ctl::Slider(Sl::Bezel),
                ));
                v.push((
                    "Край стекла окон".into(),
                    format!("{:.0}px", self.win_bezel()),
                    "То же у окон. У заголовка обычного окна край не шире половины его высоты".into(),
                    Ctl::Slider(Sl::WinBezel),
                ));
                v.push((
                    "Анимации".into(),
                    String::new(),
                    "Окна, «Пуск», панели и стекло двигаются. Выключите — всё появляется сразу: меньше работы процессору и видеокарте".into(),
                    Ctl::Switch(Sw::Anims),
                ));
                v.push((
                    "Запуск программы".into(),
                    String::new(),
                    "Откуда вырастает окно новой программы. Пока программа грузится, под иконкой дышит капля стекла".into(),
                    Ctl::Choice(Ch::Launch),
                ));
                v.push(("Закрытие окна".into(), String::new(), "Как уходит закрытое окно".into(), Ctl::Choice(Ch::Close)));
                v.push((
                    "Анимации в 10 раз медленнее".into(),
                    String::new(),
                    "Все анимации рабочего стола и окон идут в десять раз медленнее — чтобы разглядеть их по кадрам".into(),
                    Ctl::Switch(Sw::AnimSlow),
                ));
            }
            Page::Glass => {
                v.push((
                    "Цвет акцента".into(),
                    format!("#{:06x}", crate::look::accent() & 0xff_ffff),
                    "Берётся из обоев, как в Liquify из обложки: средний цвет картинки, ярче и насыщеннее. В него окрашены папки, выделение и кнопки".into(),
                    Ctl::None,
                ));
                v.push((
                    "Где".into(),
                    String::new(),
                    "У каждого места со стеклом свои затемнение, размытие и край: места рабочего стола и любая открытая программа (и те, кому уже настроено). Меню, панель задач и «Пуск» — на странице «Оформление»".into(),
                    Ctl::Choice(Ch::Place),
                ));
                let app = if self.app_mode { self.app_index().map(|a| self.m.wins[a].clone()) } else { None };
                if self.app_mode {
                    v.push((
                        "Стекло под окном".into(),
                        String::new(),
                        "Стекло под всем окном, со скруглёнными углами и тенью, даже без нашей рамки. Видно там, где программа прозрачная".into(),
                        Ctl::Switch(Sw::AppGlass),
                    ));
                }
                v.push((
                    "Затемнение".into(),
                    format!("{:.0} %", self.pval(0) * 100.0),
                    "Насколько тёмное стекло: 0 — прозрачное, 100 — сплошной тёмный фон".into(),
                    Ctl::Slider(Sl::PDim),
                ));
                v.push(("Размытие".into(), format!("{:.0}px", self.pval(1)), "Как сильно размыто то, что под стеклом. 0 — не размыто".into(), Ctl::Slider(Sl::PBlur)));
                v.push((
                    "Край стекла".into(),
                    format!("{:.0}px", self.pval(2)),
                    "Ширина полосы вдоль края, где стекло скругляется и преломляет: чем шире, тем сильнее линза".into(),
                    Ctl::Slider(Sl::PBezel),
                ));
                if let Some(a) = app {
                    v.push(("Скругление углов".into(), format!("{:.0}px", self.pval(3)), "Радиус углов окна, когда оно не развёрнуто и не прижато к краю".into(), Ctl::Slider(Sl::PRadius)));
                    if a.own || self.app_key_idx(&a.id).is_some() {
                        v.push(("Как у остальных окон".into(), String::new(), "Вернуть этому приложению обычное стекло и углы".into(), Ctl::Button(Btn::AppReset, "Сбросить")));
                    }
                }
            }
            Page::Displays => {
                v.push((
                    "Расположение".into(),
                    String::new(),
                    "Перетащите мониторы так, как они стоят на столе; края прилипают друг к другу. Шлейф — проход для курсора: потяните от разъёма на краю монитора к другому монитору, и курсор будет переходить туда через этот край, как бы они ни стояли; крестик у шлейфа (при наведении) убирает его. Голубой стык — там курсор проходит сам. Точно, по линейке — в «Калибровке» ниже".into(),
                    Ctl::Plane,
                ));
                v.push((
                    "Автоматически скрывать панель задач".into(),
                    String::new(),
                    "Панель уезжает вниз и появляется, когда курсор доходит до нижнего края экрана; развёрнутые окна занимают экран целиком. Над окном на весь экран (игрой) она открывается только клавишей Win".into(),
                    Ctl::Switch(Sw::TbAuto),
                ));
                if m.taskbar_autohide {
                    v.push((
                        "Не скрывать, пока окна не заходят на панель".into(),
                        String::new(),
                        "Панель задач уходит, только когда окно закрывает её место внизу экрана".into(),
                        Ctl::Switch(Sw::TbDesk),
                    ));
                }
                if m.mons.len() > 1 {
                    v.push(("Несколько мониторов".into(), String::new(), "То же, что Win+P".into(), Ctl::Choice(Ch::Project)));
                    v.push((
                        "Панель задач на всех мониторах".into(),
                        String::new(),
                        "Выключите — панель задач, «Пуск» и значки в углу останутся только на основном мониторе, а окна займут другие мониторы целиком".into(),
                        Ctl::Switch(Sw::TbAll),
                    ));
                }
                let sel = self.sel_mon().cloned();
                let out = sel.as_ref().and_then(|s| m.outputs.iter().find(|o| o.name == s.name));
                let desc = match out {
                    Some(o) => format!(
                        "{:.0} × {:.0} мм, {:.1}″ · {:.2} px/мм · масштаб {:.2} · позиция {:.0}, {:.0} мм",
                        o.plane[2],
                        o.plane[3],
                        o.plane[2].hypot(o.plane[3]) / 25.4,
                        o.pw as f64 / o.plane[2].max(1.0),
                        o.scale,
                        o.plane[0],
                        o.plane[1]
                    ),
                    None => "Ничего своего не показывает (выключен или повторяет другой)".into(),
                };
                v.push(("Монитор".into(), String::new(), desc, Ctl::Choice(Ch::Mon)));
                if let Some(s) = sel {
                    if m.mons.len() > 1 {
                        v.push((
                            "Основной монитор".into(),
                            String::new(),
                            "С него начинается курсор, по нему считается масштаб; в режимах Win+P «только основной» и «повторяющийся» показывается он".into(),
                            Ctl::Switch(Sw::Primary),
                        ));
                        let extend = crate::monitors::PROJECTS[m.project] == crate::monitors::Project::Extend;
                        v.push((
                            "Включён".into(),
                            String::new(),
                            if extend { String::new() } else { "Действует в режиме «Расширить»; сейчас мониторы включает Win+P".into() },
                            Ctl::Switch(Sw::MonOn),
                        ));
                    }
                    v.push(("Разрешение".into(), String::new(), String::new(), Ctl::Choice(Ch::Res)));
                    if self.rates().len() > 1 {
                        v.push(("Частота обновления".into(), String::new(), String::new(), Ctl::Choice(Ch::Hz)));
                    }
                    v.push(("Поворот".into(), String::new(), "Как монитор повёрнут на подставке: картинка поворачивается в обратную сторону".into(), Ctl::Choice(Ch::Rot)));
                    if s.vrr_cap {
                        v.push((
                            "Переменная частота (VRR)".into(),
                            String::new(),
                            "FreeSync / Adaptive-Sync: монитор ждёт кадр, а не показывает старый — меньше рывков в играх и видео".into(),
                            Ctl::Switch(Sw::Vrr),
                        ));
                    } else {
                        v.push(("Переменная частота (VRR)".into(), "нет".into(), "Этот монитор или видеокарта её не поддерживает".into(), Ctl::None));
                    }
                    if s.hdr_cap {
                        v.push((
                            "HDR".into(),
                            String::new(),
                            "10 бит на канал, BT.2020 и PQ. Обычные программы остаются такими же яркими (белый — 203 нит)".into(),
                            Ctl::Switch(Sw::Hdr),
                        ));
                    } else {
                        v.push(("HDR".into(), "нет".into(), "Монитор не сообщает о поддержке HDR (PQ) или драйвер не умеет его включать".into(), Ctl::None));
                    }
                }
                v.push((
                    "Масштаб интерфейса".into(),
                    format!("{:.0} %", self.ui_scale() * 100.0),
                    "Размер всего на основном мониторе. Остальные подстраиваются так, чтобы окно везде было одного размера в миллиметрах".into(),
                    Ctl::Slider(Sl::UiScale),
                ));
                v.push((
                    "Склеить мониторы".into(),
                    String::new(),
                    "Убрать зазоры между мониторами по горизонтали: курсор и окна переходят на соседний экран сразу, не «проваливаясь» в рамку".into(),
                    Ctl::Switch(Sw::Glue),
                ));
                v.push((
                    "Калибровка".into(),
                    String::new(),
                    "Линейки и миллиметровая сетка поверх всех мониторов: подогнать размеры по банковской карте и выровнять положение до миллиметра".into(),
                    Ctl::Button(Btn::Calibrate, "Подробно"),
                ));
            }
            Page::Wallpaper => {
                v.push((
                    "Живые обои «Частицы»".into(),
                    String::new(),
                    "2000 частиц тянутся за курсором и оставляют светящиеся следы; щелчок — по рабочему столу или по окну — разбрасывает их. Считается на видеокарте, перерисовывается только там, где есть следы".into(),
                    Ctl::Switch(Sw::Live),
                ));
                if m.live {
                    v.push((
                        "Поверх картинки".into(),
                        String::new(),
                        "Следы гаснут к выбранной картинке, а не к чёрному".into(),
                        Ctl::Switch(Sw::LivePic),
                    ));
                }
                if m.mons.len() > 1 {
                    v.push((
                        "Монитор".into(),
                        String::new(),
                        "«Все мониторы» — одна картинка через все экраны, с учётом их расположения (выбор здесь убирает картинки отдельных мониторов). Выберите монитор, чтобы дать ему свою".into(),
                        Ctl::Choice(Ch::WallMon),
                    ));
                }
                let own = self.wall_out().filter(|o| m.wallpapers.iter().any(|(n, _)| n == o));
                if let Some(o) = own {
                    v.push((format!("У {o} своя картинка"), String::new(), "Вернуть ему общую, как на остальных мониторах".into(), Ctl::Button(Btn::WallAll, "Как на всех")));
                }
                let desc = match self.wall_out() {
                    Some(o) => format!("Картинка только для {o}, на весь его экран. "),
                    None => "Одна картинка на все мониторы сразу, с учётом их расположения. ".into(),
                };
                v.push((
                    "Фон рабочего стола".into(),
                    String::new(),
                    desc + "Картинки берутся из «Изображений» (~/Pictures), /usr/share/backgrounds и /usr/share/wallpapers; JPEG и PNG",
                    Ctl::Walls,
                ));
            }
            Page::Sound => {
                if self.pulse.is_none() {
                    let e = self.pulse_err.clone().unwrap_or_default();
                    v.push(("Нет связи со звуковым сервером".into(), String::new(), format!("Нужен PulseAudio или pipewire-pulse. {e}"), Ctl::None));
                    return v;
                }
                let out = self.sound_dev(false);
                v.push((
                    "Громкость".into(),
                    format!("{:.0} %", self.vol(false)),
                    out.as_ref().map_or("Нет устройства вывода".into(), |d| d.desc.clone()),
                    Ctl::Slider(Sl::OutVol),
                ));
                v.push(("Без звука".into(), String::new(), String::new(), Ctl::Switch(Sw::OutMute)));
                v.push(("Устройство вывода".into(), String::new(), String::new(), Ctl::Devices(false)));
                v.push((
                    "Звук уведомлений".into(),
                    String::new(),
                    "Короткий стеклянный звон, когда приходит уведомление".into(),
                    Ctl::Switch(Sw::Sounds),
                ));
                if !self.audio.sources.is_empty() {
                    let inp = self.sound_dev(true);
                    v.push((
                        "Микрофон".into(),
                        format!("{:.0} %", self.vol(true)),
                        inp.as_ref().map_or(String::new(), |d| d.desc.clone()),
                        Ctl::Slider(Sl::InVol),
                    ));
                    v.push(("Выключить микрофон".into(), String::new(), String::new(), Ctl::Switch(Sw::InMute)));
                    v.push(("Устройство ввода".into(), String::new(), String::new(), Ctl::Devices(true)));
                }
            }
            Page::Bluetooth => {
                let Some(st) = self.bt.as_ref().map(|b| &b.state) else { return v };
                if let Some(m) = &st.missing {
                    v.push(("Bluetooth недоступен".into(), String::new(), m.clone(), Ctl::None));
                    return v;
                }
                let desc = match (&st.error, st.powered) {
                    (Some(e), _) => e.clone(),
                    (None, true) if st.discovering => "Включён · ищу устройства рядом. Наушники переведите в режим сопряжения".into(),
                    (None, true) => "Включён".into(),
                    (None, false) => "Выключен".into(),
                };
                v.push(("Bluetooth".into(), String::new(), desc, Ctl::Switch(Sw::BtPower)));
                if st.powered {
                    if st.devices.iter().any(|d| d.paired) {
                        v.push(("Мои устройства".into(), String::new(), "Нажмите, чтобы подключить или отключить".into(), Ctl::Bt(false)));
                    }
                    let found = st.devices.iter().filter(|d| !d.paired).count();
                    let desc = if found == 0 { "Пока ничего не найдено".to_string() } else { "Нажмите, чтобы сопрячь и подключить".to_string() };
                    v.push(("Другие устройства".into(), String::new(), desc, Ctl::Bt(true)));
                }
            }
            Page::Mouse => {
                v.push((
                    "Кнопки мыши".into(),
                    String::new(),
                    "У каждой кнопки два назначения: обычное и пока зажата кнопка G-Shift (назначьте её любой кнопке). Сочетание клавиш держится, пока держится кнопка. Своё сочетание или команду можно вписать в ~/.config/resc-desk/mouse.conf: bind side 1 key ctrl+shift+t, bind extra 0 cmd firefox".into(),
                    Ctl::None,
                ));
                v.push((
                    "Logitech G502 HERO".into(),
                    String::new(),
                    "Щёлкните кнопку на мыши или её подпись — ниже выберите, что она делает. G6–G9 пока меняют DPI внутри самой мыши: чтобы назначать и их, desk должен говорить с мышью напрямую (правило udev для hidraw)".into(),
                    Ctl::MousePic,
                ));
                v.push(("Кнопка".into(), String::new(), String::new(), Ctl::Choice(Ch::MBtn)));
                v.push(("Когда".into(), String::new(), String::new(), Ctl::Choice(Ch::MLayer)));
                v.push(("Что делает".into(), String::new(), String::new(), Ctl::Choice(Ch::MAct)));
                let desc = match &self.medit_err {
                    Some(e) => format!("Не понял: {e}. Enter — применить, Esc — отмена"),
                    None => "Впишите и нажмите Enter. Сочетание: key ctrl+shift+t · команда: cmd firefox · автокликер: click left 20 (пока держишь) или click left 20 toggle (вкл/выкл) · макрос: macro ctrl+c, 50, ctrl+v (числа — паузы в мс, click left — клик) · macro-loop … — повторять, пока держишь".into(),
                };
                v.push(("Своё действие".into(), String::new(), if self.medit_on == Some(Fld::Mouse) || self.medit_err.is_none() { desc } else { "Впишите и нажмите Enter".into() }, Ctl::Edit(Fld::Mouse)));
            }
            Page::Net => {
                let Some(h) = &self.hs else {
                    v.push(("Сеть недоступна".into(), String::new(), self.hs_err.clone().unwrap_or_else(|| "Нужен NetworkManager".into()), Ctl::None));
                    return v;
                };
                let band5 = &self.hs_want.2;
                let state = match (&self.hs_err, &h.active, &h.wifi_dev) {
                    (Some(e), ..) => e.clone(),
                    (None, _, None) => "Нет Wi-Fi адаптера".into(),
                    (None, Some((_, 2)), _) => format!("Включён · сеть «{}» на {} ГГц. Подключитесь к ней с телефона или шлема — интернет пойдёт через этот компьютер", h.ssid, if h.band5 { "5" } else { "2,4" }),
                    (None, Some(_), _) => "Включается…".into(),
                    (None, None, _) => "Этот компьютер раздаёт свой интернет по Wi-Fi: к нему подключаются телефон, шлем VR, ноутбук. Пока он раздаёт, сам к другим Wi-Fi сетям не подключается".into(),
                };
                v.push(("Режим модема".into(), String::new(), state, Ctl::Switch(Sw::Hotspot)));
                let err = |f: Fld| if self.medit_on == Some(f) { self.medit_err.clone() } else { None };
                v.push(("Имя сети".into(), String::new(), err(Fld::HsName).unwrap_or_else(|| "Так сеть видна на других устройствах. Щёлкните, впишите и нажмите Enter".into()), Ctl::Edit(Fld::HsName)));
                v.push(("Пароль".into(), String::new(), err(Fld::HsPass).unwrap_or_else(|| "От 8 до 63 символов, WPA2".into()), Ctl::Edit(Fld::HsPass)));
                v.push((
                    "Диапазон".into(),
                    String::new(),
                    match h.channel {
                        c if c > 0 && h.band5 == *band5 => format!("Канал {c}: подбирается сам из тех, на которых адаптеру разрешено раздавать"),
                        _ => "Канал подбирается сам из тех, на которых адаптеру разрешено раздавать".into(),
                    },
                    Ctl::Choice(Ch::Band),
                ));
            }
            Page::Lcd => {
                let l = &self.lcd;
                if !l.present {
                    v.push((
                        "Мини-экран не настроен".into(),
                        String::new(),
                        "Экраны на водянке или в корпусе (USB 33c3, HONGTAI / LOVINGCOOL) работают через hongtai-panel: установите его, и настройки появятся здесь".into(),
                        Ctl::None,
                    ));
                    return v;
                }
                let now = crate::minipanel::MODES[l.mode_idx()].1;
                let (state, desc) = match (&self.show_on, l.plugged, l.running) {
                    (Some(s), _, _) => ("Занят шоу".to_string(), format!("Сейчас на нём играет шоу «{s}» из «Подсветки». Когда оно закончится, экран вернётся к своему режиму")),
                    (None, false, _) => ("Не подключён".to_string(), "Экран не найден: проверьте USB-кабель водянки".to_string()),
                    (None, true, false) => ("Остановлен".to_string(), "Служба hongtai-panel не запущена: выберите любой режим, и она запустится".to_string()),
                    (None, true, true) => ("Подключён".to_string(), format!("Сейчас: {now} · {} кадров/с · яркость {} %", l.fps, l.brightness)),
                };
                v.push(("Экран".into(), state, desc, Ctl::None));
                if let Some(e) = &self.lcd_err {
                    v.push(("Не получилось сохранить".into(), String::new(), e.clone(), Ctl::None));
                }
                v.push(("Режим".into(), String::new(), "Что показывать на экране".into(), Ctl::Choice(Ch::LcdMode)));
                match crate::minipanel::MODES[l.mode_idx()].0 {
                    "desk" => v.push((
                        "Экран как монитор".into(),
                        String::new(),
                        "Он появляется в «Мониторах» как LCD: поставьте его там, где он стоит на столе, и переносите на него окна".into(),
                        Ctl::None,
                    )),
                    "media" => {
                        let names: Vec<String> = l.media.iter().map(|p| p.rsplit('/').next().unwrap_or(p).to_string()).collect();
                        let desc = if names.is_empty() {
                            "Пока ничего: добавьте картинки и видео в окне hongtai-panel. Картинки сменяют друг друга, видео идёт по кругу".to_string()
                        } else {
                            format!("{} · картинки сменяют друг друга, видео идёт по кругу", names.join(", "))
                        };
                        v.push(("Фон".into(), String::new(), desc, Ctl::Button(Btn::LcdGui, "Выбрать…")));
                        v.push(("Масштабирование".into(), String::new(), String::new(), Ctl::Choice(Ch::LcdFit)));
                        v.push(("Датчики поверх фона".into(), String::new(), "CPU, GPU, RAM и сеть поверх картинки".into(), Ctl::Switch(Sw::LcdOverlay)));
                    }
                    "stats" => v.push(("Макет".into(), String::new(), String::new(), Ctl::Choice(Ch::LcdLayout))),
                    "music" => v.push(("Визуализатор".into(), String::new(), "Рисует звук, который играет в системе".into(), Ctl::Choice(Ch::LcdVis))),
                    _ => v.push(("Повтор экрана".into(), String::new(), "Какой монитор или окно повторять, спросит окно выбора экрана".into(), Ctl::None)),
                }
                v.push(("Частота кадров".into(), String::new(), "Выше — плавнее, но больше нагрузка".into(), Ctl::Choice(Ch::LcdFps)));
                v.push(("Яркость".into(), format!("{} %", self.lcd_bri()), String::new(), Ctl::Slider(Sl::LcdBri)));
                v.push(("Поворот".into(), String::new(), "Как экран установлен".into(), Ctl::Choice(Ch::LcdRot)));
            }
            Page::Rgb => {
                let Some(shows) = &self.shows else {
                    v.push((
                        "Шоу не установлены".into(),
                        String::new(),
                        "Шоу под видео играет edit-lights (~/.local/bin/edit-lights): видео на мини-экране, а подсветка, клавиатура, лента и мониторы — в такт ему".into(),
                        Ctl::None,
                    ));
                    return v;
                };
                if shows.is_empty() {
                    v.push(("Шоу пока нет".into(), String::new(), "edit-lights не нашёл ни одного шоу в своей папке shows".into(), Ctl::None));
                }
                for (i, sh) in shows.iter().enumerate().take(u8::MAX as usize) {
                    let on = self.show_on.as_deref() == Some(sh.name.as_str());
                    if !sh.has_video {
                        v.push((sh.title.clone(), String::new(), format!("Нет видео: {}", sh.video), Ctl::None));
                        continue;
                    }
                    let desc = if on { format!("{} · играет по кругу", sh.desc) } else { sh.desc.clone() };
                    v.push((sh.title.clone(), if on { "Играет".into() } else { String::new() }, desc, Ctl::Button(Btn::Show(i as u8), if on { "Остановить" } else { "Запустить" })));
                }
                if self.lights_left {
                    v.push((
                        "Подсветка осталась от шоу".into(),
                        String::new(),
                        "Шоу оборвалось и не вернуло подсветку: вернуть её такой, какой она была до него".into(),
                        Ctl::Button(Btn::Restore, "Вернуть"),
                    ));
                }
            }
            Page::About => {
                v.push((
                    "resc-desk".into(),
                    env!("CARGO_PKG_VERSION").into(),
                    format!("Свой Wayland-композитор и рабочий стол · версия {}", crate::update::pretty(crate::update::BUILD)),
                    Ctl::None,
                ));
                let (desc, label) = match &self.upd {
                    Upd::Idle => (format!("Новые версии приходят из релизов github.com/{}", crate::update::REPO), "Проверить"),
                    Upd::Busy(s) => (s.to_string(), "…"),
                    Upd::UpToDate => ("Установлена последняя версия".into(), "Проверить"),
                    Upd::Newer(r) => {
                        let notes: Vec<&str> = r.notes.lines().map(|l| l.trim().trim_start_matches("- ")).filter(|l| !l.is_empty()).take(4).collect();
                        let mut s = format!("Есть новая версия от {}", crate::update::pretty(&r.tag));
                        if !notes.is_empty() {
                            s.push_str(": ");
                            s.push_str(&notes.join(" · "));
                        }
                        (s, "Обновить")
                    }
                    Upd::Installed(t) => (format!("Версия от {} установлена. Перезапуск закроет все открытые окна", crate::update::pretty(t)), "Перезапустить"),
                    Upd::Failed(e) => (format!("Не получилось: {e}"), "Ещё раз"),
                };
                v.push(("Обновления".into(), String::new(), desc, Ctl::Button(Btn::Update, label)));
                v.push(("Отрисовка".into(), String::new(), m.renderer.clone(), Ctl::None));
                let mut s = m.session.split_whitespace();
                let (wl, x) = (s.next().unwrap_or("?"), s.next().unwrap_or("-"));
                v.push(("Сеанс".into(), String::new(), format!("Wayland: {wl} · X11: {}", if x == "-" { "нет" } else { x }), Ctl::None));
                if let Some(cpu) = read_first("/proc/cpuinfo", "model name") {
                    v.push(("Процессор".into(), String::new(), cpu, Ctl::None));
                }
                if let Some(mem) = read_first("/proc/meminfo", "MemTotal") {
                    let kb: f64 = mem.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0.0);
                    v.push(("Память".into(), String::new(), format!("{:.1} ГБ", kb / 1024.0 / 1024.0), Ctl::None));
                }
                if let Ok(k) = std::fs::read_to_string("/proc/sys/kernel/osrelease") {
                    v.push(("Ядро Linux".into(), String::new(), k.trim().to_string(), Ctl::None));
                }
            }
        }
        v
    }

    fn layout(&self) -> Layout {
        let nav = (0..PAGES.len()).map(|i| Rect::new(12, TOP + i as i32 * (NAV_H + 4), SIDE_W - 24, NAV_H)).collect();
        let cx = SIDE_W + PAD;
        let cw = (self.w - SIDE_W - 2 * PAD).clamp(200, 760);
        let view = Rect::from_edges(SIDE_W, TOP - 8, self.w, self.h);
        let mut y = TOP - self.scroll.value.round() as i32;
        let y0 = y;
        let mut rows = Vec::new();
        for (name, value, desc, ctl) in self.rows_of() {
            let side_w = match ctl {
                Ctl::Switch(_) => SWITCH_W as i32 + GAP,
                Ctl::Button(..) => BTN_W + GAP,
                _ => 0,
            };
            let text_w = cw - 2 * CARD_PAD - side_w;
            let desc = if desc.is_empty() { Vec::new() } else { wrap_desc(&desc, text_w) };
            let mut h = CARD_PAD + 20 + if desc.is_empty() { 0 } else { 3 + desc.len() as i32 * DESC_LINE } + CARD_PAD;
            if let Ctl::Slider(_) = ctl {
                h += SLIDER_H - 2;
            }
            let body_y = h - CARD_PAD;
            match ctl {
                Ctl::Walls => {
                    let (cols, _, th) = self.wall_grid(cw);
                    let rows = (self.walls.len() as i32 + cols - 1) / cols;
                    h += 6 + rows * (th + TILE_LABEL + TILE_GAP) - TILE_GAP;
                }
                Ctl::Devices(input) => h += self.devices(input).len().max(1) as i32 * DEV_ROW - 6,
                Ctl::Bt(others) => h += (self.bt_devs(others).len() as i32 * DEV_ROW - 6).max(0),
                Ctl::Choice(ch) => h += self.shown(ch).len() as i32 * DEV_ROW - 6,
                Ctl::Plane => h += PLANE_H,
                Ctl::Edit(_) => h += EDIT_H,
                Ctl::MousePic => h += PIC_H,
                _ => {}
            }
            let card = Rect::new(cx, y, cw, h);
            let at = match ctl {
                Ctl::Switch(_) => Rect::new(card.x1() - CARD_PAD - SWITCH_W as i32, card.y + (card.h - SWITCH_H as i32) / 2, SWITCH_W as i32, SWITCH_H as i32),
                Ctl::Slider(_) => Rect::new(card.x + CARD_PAD, card.y1() - CARD_PAD - SLIDER_H + 4, card.w - 2 * CARD_PAD, SLIDER_H),
                Ctl::Button(..) => Rect::new(card.x1() - CARD_PAD - BTN_W, card.y + (card.h - BTN_H) / 2, BTN_W, BTN_H),
                Ctl::Walls | Ctl::Devices(_) | Ctl::Choice(_) | Ctl::Plane | Ctl::Bt(_) | Ctl::Edit(_) | Ctl::MousePic => Rect::from_edges(card.x + CARD_PAD, card.y + body_y + 6, card.x1() - CARD_PAD, card.y1() - CARD_PAD),
                Ctl::None => Rect::default(),
            };
            rows.push(Row { name, value, desc, ctl, card, at });
            y += h + 10;
        }
        Layout { nav, rows, view, total: y - y0 + 16 }
    }

    fn set_page(&mut self, p: Page) {
        if self.page != p {
            self.page = p;
            self.scroll.snap(0.0);
            self.page_t.snap(0.0);
            self.page_t.to(1.0);
            // The new page's hovers and selections start at rest.
            self.anims.0.retain(|(k, _)| !matches!(k, AK::WallHot(_) | AK::WallSel(_) | AK::DevHot(..)));
            self.devs = [None, None];
        }
        // Looking for devices only while the page is open.
        if let Some(b) = &self.bt {
            b.send(crate::bt::Cmd::Scan(p == Page::Bluetooth));
        }
        match p {
            Page::Bluetooth if self.bt.is_none() => {
                let b = crate::bt::Bt::start();
                b.send(crate::bt::Cmd::Scan(true));
                self.bt = Some(b);
            }
            Page::Sound => self.sound_refresh(),
            Page::Lcd => {
                self.lcd = crate::minipanel::read();
                self.show_on = crate::minipanel::show_running();
            }
            Page::Rgb => self.shows_refresh(),
            Page::Wallpaper => self.walls_start(),
            Page::Net => self.hs_refresh(),
            _ => {}
        }
    }

    fn slider_at(&mut self, sl: Sl, x: f64) {
        let l = self.layout();
        let Some(row) = l.rows.iter().find(|r| r.ctl == Ctl::Slider(sl)) else { return };
        let k = ((x - row.at.x as f64) / row.at.w.max(1) as f64).clamp(0.0, 1.0);
        self.drag_val = match sl {
            Sl::Blur => {
                let step = crate::glass::BLUR_STEP as f64;
                (k * self.m.max_blur as f64 / step).round() * step
            }
            Sl::Bezel | Sl::WinBezel => {
                let step = crate::glass::BEZEL_STEP as f64;
                (k * self.m.max_bezel as f64 / step).round() * step
            }
            Sl::UiScale => ((UI_MIN + k * (UI_MAX - UI_MIN)) / UI_STEP).round() * UI_STEP,
            Sl::OutVol | Sl::InVol => (k * crate::pulse::MAX_PERCENT as f64).round(),
            Sl::PDim => (k * 20.0).round() / 20.0,
            Sl::PBlur => {
                let step = crate::glass::BLUR_STEP as f64;
                (k * crate::look::MAX_BLUR as f64 / step).round() * step
            }
            Sl::PBezel => {
                let step = crate::glass::BEZEL_STEP as f64;
                (k * crate::look::MAX_BEZEL as f64 / step).round() * step
            }
            Sl::PRadius => (k * crate::look::MAX_RADIUS as f64).round(),
            Sl::LcdBri => (k * 20.0).round() * 5.0,
        };
        // Glass follows the slider at once.
        if let Some(i) = [Sl::PDim, Sl::PBlur, Sl::PBezel, Sl::PRadius].iter().position(|s| *s == sl) {
            let v = self.drag_val as f32;
            if (self.pstored(i) - v).abs() > 1e-4 {
                self.send_place(i, v);
            }
        }
        // Volume follows the slider at once.
        if matches!(sl, Sl::OutVol | Sl::InVol) {
            let input = sl == Sl::InVol;
            let v = self.drag_val as u32;
            if let Some(dev) = self.sound_dev(input).filter(|d| d.percent() != v) {
                self.sound_op(|p, _| p.set_volume(&dev, input, v));
            }
        }
    }

    fn press(&mut self, x: f64, y: f64) {
        let l = self.layout();
        // «Своё действие»: a click in it starts typing (the action as it is, all selected), a
        // click elsewhere ends it.
        if let Some(at) = l.rows.iter().find(|r| r.ctl == Ctl::MousePic && r.at.contains(x, y)).map(|r| r.at) {
            self.mpic_press(at, x, y);
            return;
        }
        let on_edit = l.rows.iter().find_map(|r| match r.ctl {
            Ctl::Edit(f) if r.at.contains(x, y) => Some(f),
            _ => None,
        });
        if let Some(f) = on_edit.filter(|f| self.medit_on != Some(*f)) {
            let text = match f {
                Fld::Mouse => self.mbind(self.mbtn, self.mlayer),
                Fld::HsName => self.hs_want.0.clone(),
                Fld::HsPass => self.hs_want.1.clone(),
            };
            self.medit.set(&text);
            let n = self.medit.len();
            self.medit.select(0, n);
            self.medit_on = Some(f);
            self.medit_err = None;
        } else if on_edit.is_none() {
            self.medit_on = None;
        }
        if let Some(i) = l.nav.iter().position(|r| r.contains(x, y)) {
            self.set_page(PAGES[i].0);
            return;
        }
        if !l.view.contains(x, y) {
            return;
        }
        let hit = l.rows.iter().find(|r| r.card.contains(x, y));
        if let Some(open) = self.ch_open {
            if hit.map_or(true, |r| r.ctl != Ctl::Choice(open)) {
                self.ch_open = None;
                self.chs[open.idx()] = None;
            }
        }
        let Some(row) = hit else { return };
        match row.ctl {
            Ctl::Choice(ch) if Self::drops(ch) => {
                let shown = self.shown(ch);
                let r = ((y - row.at.y as f64) / DEV_ROW as f64).floor();
                if r >= 0.0 && (r as usize) < shown.len() {
                    if self.ch_open == Some(ch) {
                        let i = shown[r as usize];
                        self.ch_open = None;
                        if i != self.choice(ch) {
                            self.lcd_choose(ch, i);
                        }
                    } else {
                        self.ch_open = Some(ch);
                    }
                    // (The rows below move: the selection starts again where it is now.)
                    self.chs[ch.idx()] = None;
                }
            }
            Ctl::Switch(Sw::Frost) => {
                let on = !self.m.frosted;
                self.m.frosted = on;
                send(&format!("glass {} {}", if on { "on" } else { "off" }, self.m.blur));
            }
            Ctl::Switch(Sw::Glue) => {
                let on = !self.m.glue;
                self.m.glue = on;
                send(&format!("glue {}", if on { "on" } else { "off" }));
                send("save");
                self.refresh();
            }
            Ctl::Slider(sl) if row.at.inflate(6).contains(x, y) => {
                self.drag = Some(sl);
                self.slider_at(sl, x);
            }
            Ctl::Button(Btn::Calibrate, _) if row.at.contains(x, y) => send("calibrate"),
            Ctl::Button(Btn::WallAll, _) if row.at.contains(x, y) => {
                if let Some(o) = self.wall_out().map(str::to_string) {
                    send(&format!("wallpaper-on {o} all"));
                    self.m.wallpapers.retain(|(n, _)| *n != o);
                }
            }
            Ctl::Button(Btn::Update, _) if row.at.contains(x, y) => self.upd_press(),
            Ctl::Button(Btn::LcdGui, _) if row.at.contains(x, y) => crate::minipanel::open_gui(),
            Ctl::Button(Btn::Show(i), _) if row.at.contains(x, y) => {
                let Some(show) = self.shows.as_ref().and_then(|v| v.get(i as usize)).cloned() else { return };
                if self.show_on.as_deref() == Some(show.name.as_str()) {
                    crate::minipanel::stop();
                    self.show_on = None;
                } else {
                    // A show already playing is stopped by the new one first (edit-lights plays one at a time).
                    crate::minipanel::play(&show.name);
                    self.show_on = Some(show.name);
                    self.lights_left = false;
                }
                // Starting or stopping takes a few seconds: keep the button as pressed until it is done,
                // or the next look finds the old state and a second press starts it twice.
                self.show_read = sys::now_ns() + 6_000_000_000;
            }
            Ctl::Button(Btn::Restore, _) if row.at.contains(x, y) => {
                crate::minipanel::restore();
                self.lights_left = false;
            }
            Ctl::Switch(Sw::LcdOverlay) => {
                let on = !self.lcd.overlay;
                self.lcd_apply(|| crate::minipanel::set_bool("overlay", on));
            }
            Ctl::Switch(sw @ (Sw::OutMute | Sw::InMute)) => {
                let input = sw == Sw::InMute;
                if let Some(dev) = self.sound_dev(input) {
                    self.sound_op(|p, _| p.set_mute(&dev, input, !dev.mute));
                }
            }
            Ctl::Choice(Ch::Place) => {
                let shown = self.shown(Ch::Place);
                let r = ((y - row.at.y as f64) / DEV_ROW as f64).floor();
                if r >= 0.0 && (r as usize) < shown.len() {
                    if self.app_open {
                        let i = shown[r as usize];
                        self.app_mode = i >= FIXED_PLACES;
                        if self.app_mode {
                            if let Some(w) = self.m.wins.get(i - FIXED_PLACES) {
                                self.app_sel = w.id.clone();
                            }
                        } else {
                            self.place = i;
                        }
                        self.app_open = false;
                    } else {
                        self.app_open = true;
                    }
                    // (The rows below move: the selection starts again where it is now.)
                    self.chs[Ch::Place.idx()] = None;
                }
            }
            Ctl::Switch(Sw::AppGlass) => {
                if let Some(a) = self.app_index() {
                    self.m.wins[a].on = !self.m.wins[a].on;
                    self.m.wins[a].own = true;
                    self.send_win(a);
                }
            }
            Ctl::Button(Btn::AppReset, _) if row.at.contains(x, y) => {
                if let Some(a) = self.app_index() {
                    let id = self.m.wins[a].id.clone();
                    send(&format!("glass-window {id} reset"));
                    if self.app_key_idx(&id).is_some() {
                        send(&format!("glass-place app:{id} reset"));
                    }
                    self.refresh();
                }
            }
            Ctl::Choice(ch) => {
                let i = ((y - row.at.y as f64) / DEV_ROW as f64).floor();
                if i >= 0.0 && (i as usize) < self.opts(ch).len() {
                    let i = i as usize;
                    match ch {
                        Ch::Launch => self.m.anim_launch = i,
                        Ch::Close => self.m.anim_close = i,
                        Ch::Place => {
                            self.app_mode = i >= FIXED_PLACES;
                            if !self.app_mode {
                                self.place = i;
                            }
                        }
                        Ch::App => {}
                        Ch::MBtn => self.mbtn = i,
                        Ch::MLayer => self.mlayer = i,
                        Ch::MAct => {
                            if let (Some((_, spec)), Some(b)) = (MOUSE_ACTS.get(i), crate::mousebind::BUTTONS.get(self.mbtn)) {
                                send(&format!("mouse-bind {} {} {spec}", b.0, self.mlayer));
                                self.refresh();
                            }
                        }
                        Ch::Project => {
                            self.m.project = i;
                            send(&format!("project {}", crate::monitors::PROJECTS[i].key()));
                            self.refresh();
                        }
                        Ch::Mon => {
                            if let Some(m) = self.m.mons.get(i) {
                                self.mon = m.name.clone();
                            }
                        }
                        Ch::Res => {
                            let (w, h) = self.sizes()[i];
                            let Some(m) = self.sel_mon() else { return };
                            // The same refresh if it has it at that size, else the highest.
                            let rates: Vec<i32> = m.modes.iter().filter(|x| (x.0, x.1) == (w, h)).map(|x| x.2).collect();
                            let r = if rates.contains(&m.mhz) { m.mhz } else { rates.iter().copied().max().unwrap_or(m.mhz) };
                            self.mon_cmd(&format!("mode {w}x{h}@{r}"));
                        }
                        Ch::Hz => {
                            let r = self.rates()[i];
                            let Some((w, h)) = self.sel_mon().map(|m| (m.w, m.h)) else { return };
                            self.mon_cmd(&format!("mode {w}x{h}@{r}"));
                        }
                        Ch::Rot => self.mon_cmd(&format!("rot {}", i * 90)),
                        Ch::WallMon => self.wall_mon = i,
                        Ch::LcdMode | Ch::LcdLayout | Ch::LcdVis | Ch::LcdFit | Ch::LcdFps | Ch::LcdRot => self.lcd_choose(ch, i),
                        Ch::Band => {
                            if self.hs_want.2 != (i == 1) {
                                self.hs_want.2 = i == 1;
                                self.hs_apply(None);
                            }
                        }
                    }
                    if matches!(ch, Ch::Launch | Ch::Close) {
                        send(&format!("anim {} {i}", if ch == Ch::Launch { "launch" } else { "close" }));
                    }
                }
            }
            Ctl::Switch(Sw::Live) => {
                self.m.live = !self.m.live;
                send(&format!("livewall {}", if !self.m.live { "off" } else if self.m.live_pic { "picture" } else { "on" }));
                self.refresh();
            }
            Ctl::Switch(Sw::LivePic) => {
                self.m.live_pic = !self.m.live_pic;
                send(&format!("livewall {}", if self.m.live_pic { "picture" } else { "on" }));
                self.refresh();
            }
            Ctl::Switch(Sw::TbDesk) => {
                self.m.taskbar_keep_desktop = !self.m.taskbar_keep_desktop;
                send(&format!("taskbar-desktop {}", if self.m.taskbar_keep_desktop { "on" } else { "off" }));
                self.refresh();
            }
            Ctl::Switch(Sw::Hotspot) => {
                let on = self.hs.as_ref().map_or(false, |h| h.active.is_none());
                self.hs_apply(Some(on));
            }
            Ctl::Switch(Sw::Anims) => {
                self.m.anims = !self.m.anims;
                send(&format!("animations {}", if self.m.anims { "on" } else { "off" }));
                self.refresh();
            }
            Ctl::Switch(Sw::AnimSlow) => {
                self.m.anim_slow = !self.m.anim_slow;
                send(&format!("anim-slow {}", if self.m.anim_slow { "on" } else { "off" }));
                self.refresh();
            }
            Ctl::Switch(Sw::Sounds) => {
                self.m.sounds = !self.m.sounds;
                send(&format!("sounds {}", if self.m.sounds { "on" } else { "off" }));
                if self.m.sounds {
                    crate::chime::play(crate::chime::Sound::Notify);
                }
                self.refresh();
            }
            Ctl::Switch(Sw::TbAuto) => {
                self.m.taskbar_autohide = !self.m.taskbar_autohide;
                send(&format!("taskbar-autohide {}", if self.m.taskbar_autohide { "on" } else { "off" }));
                self.refresh();
            }
            Ctl::Switch(Sw::TbAll) => {
                self.m.taskbar_all = !self.m.taskbar_all;
                send(&format!("taskbar {}", if self.m.taskbar_all { "all" } else { "main" }));
                self.refresh();
            }
            Ctl::Switch(sw @ (Sw::Primary | Sw::MonOn | Sw::Vrr | Sw::Hdr)) => {
                let Some(m) = self.sel_mon().cloned() else { return };
                match sw {
                    Sw::Primary if !m.primary => {
                        send(&format!("primary {}", m.name));
                        self.refresh();
                    }
                    Sw::MonOn => self.mon_cmd(if m.on && m.mirror.is_none() { "off" } else { "on" }),
                    Sw::Vrr => self.mon_cmd(if m.vrr { "vrr off" } else { "vrr on" }),
                    Sw::Hdr => self.mon_cmd(if m.hdr { "hdr off" } else { "hdr on" }),
                    _ => {}
                }
            }
            Ctl::Plane => {
                let px = self.plane_xf(row.at);
                // A passage's remove button (shown while the pointer is on it) takes it away.
                let (cs, _) = self.cables(&px);
                let gone = cs.iter().enumerate().find_map(|(i, c)| {
                    let b = crate::cables::x_spot(c.as_ref()?);
                    ((b.0 - x).hypot(b.1 - y) <= UNLINK_R + 2.0).then_some(i)
                });
                if let Some(i) = gone {
                    let (a, side, b) = self.m.links[i].clone();
                    send(&format!("unlink {a} {} {b}", side.key()));
                    self.refresh();
                    return;
                }
                // A knob on an edge: a passage is drawn from there.
                if let Some((i, side)) = self.knob_at(&px, x, y) {
                    self.mon = self.m.outputs[i].name.clone();
                    self.ldrag = Some(LDrag { i, side, px });
                    return;
                }
                let hit = self.m.outputs.iter().rposition(|o| px.r(o.plane).contains(x, y));
                if let Some(i) = hit {
                    let o = &self.m.outputs[i];
                    let (mx, my) = px.mm(x, y);
                    self.mon = o.name.clone();
                    self.pdrag = Some(PDrag { i, grab: (mx - o.plane[0], my - o.plane[1]), px, moved: false });
                }
            }
            Ctl::Switch(Sw::BtPower) => {
                if let Some(b) = &self.bt {
                    b.send(crate::bt::Cmd::Power(!b.state.powered));
                }
            }
            Ctl::Bt(others) => {
                let i = ((y - row.at.y as f64) / DEV_ROW as f64).floor();
                let dev = if i >= 0.0 { self.bt_devs(others).get(i as usize).cloned() } else { None };
                if let (Some(d), Some(b)) = (dev, &self.bt) {
                    use crate::bt::Cmd;
                    let r = dev_rect(row.at, i as usize);
                    let busy = b.state.busy.is_some();
                    if !others && x >= (r.x1() - BT_FORGET_W) as f64 {
                        b.send(Cmd::Forget(d.path));
                    } else if busy {
                        // One at a time.
                    } else if others {
                        b.send(Cmd::Pair(d.path));
                    } else if d.connected {
                        b.send(Cmd::Disconnect(d.path));
                    } else {
                        b.send(Cmd::Connect(d.path));
                    }
                }
            }
            Ctl::Devices(input) => {
                let i = ((y - row.at.y as f64) / DEV_ROW as f64).floor();
                if i >= 0.0 {
                    if let Some(dev) = self.devices(input).get(i as usize).cloned() {
                        self.sound_op(|p, _| p.set_default(&dev.name, input));
                    }
                }
            }
            Ctl::Walls => {
                let tiles = self.wall_tiles(row.at);
                if let Some(i) = tiles.iter().position(|t| t.inflate(4).contains(x, y)) {
                    let p = self.walls[i].0.clone();
                    let out = self.wall_out().map(str::to_string);
                    let cmd = match (&out, &p) {
                        // The built-in picture spans them all: a monitor's own goes.
                        (Some(o), None) => format!("wallpaper-on {o} all"),
                        (Some(o), Some(p)) => format!("wallpaper-on {o} {p}"),
                        (None, p) => format!("wallpaper {}", p.as_deref().unwrap_or("default")),
                    };
                    match crate::ipc::request(&cmd) {
                        Ok(r) if r.contains("err ") => eprintln!("settings: {r}"),
                        Err(e) => eprintln!("settings: {e}"),
                        _ => {}
                    }
                    match (out, p) {
                        (Some(o), p) => {
                            self.m.wallpapers.retain(|(n, _)| *n != o);
                            if let Some(p) = p {
                                self.m.wallpapers.push((o, p));
                            }
                        }
                        (None, p) => {
                            self.m.wallpapers.clear();
                            self.m.wallpaper = p;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn release(&mut self) {
        if let Some(l) = self.ldrag.take() {
            // Let go over another monitor: the passage is made.
            let to = self.ptr.and_then(|(x, y)| self.m.outputs.iter().rposition(|o| l.px.r(o.plane).contains(x, y)));
            if let (Some(t), Some(a)) = (to.filter(|t| *t != l.i), self.m.outputs.get(l.i)) {
                let b = &self.m.outputs[t];
                send(&format!("link {} {} {}", a.name, l.side.key(), b.name));
                self.refresh();
            }
            return;
        }
        if let Some(d) = self.pdrag.take() {
            if d.moved {
                if let Some(o) = self.m.outputs.get(d.i) {
                    let p = o.plane;
                    send(&format!("set-plane {} {:.1} {:.1} {:.2} {:.2}", o.name, p[0], p[1], p[2], p[3]));
                    send("save");
                }
                self.refresh();
            }
            return;
        }
        match self.drag.take() {
            Some(Sl::Blur) => {
                if (self.drag_val as f32 - self.m.blur).abs() > 0.01 {
                    self.m.blur = self.drag_val as f32;
                    send(&format!("glass {} {}", if self.m.frosted { "on" } else { "off" }, self.m.blur));
                }
            }
            Some(sl @ (Sl::Bezel | Sl::WinBezel)) => {
                let v = self.drag_val as f32;
                let cur = if sl == Sl::Bezel { &mut self.m.bezel } else { &mut self.m.win_bezel };
                if (v - *cur).abs() > 0.01 {
                    *cur = v;
                    send(&format!("bezel {} {}", self.m.bezel, self.m.win_bezel));
                }
            }
            Some(Sl::OutVol | Sl::InVol) => self.sound_refresh(),
            Some(Sl::PDim | Sl::PBlur | Sl::PBezel | Sl::PRadius) => {}
            Some(Sl::LcdBri) => {
                let v = self.drag_val.round() as i32;
                if v != self.lcd.brightness {
                    self.lcd.brightness = v;
                    self.lcd_apply(|| crate::minipanel::set_num("brightness", v));
                }
            }
            Some(Sl::UiScale) => {
                if (self.drag_val - self.m.ui_scale).abs() > 1e-9 {
                    self.m.ui_scale = self.drag_val;
                    send(&format!("ui-scale {}", self.drag_val));
                    send("save");
                    self.refresh();
                }
            }
            None => {}
        }
    }

    fn motion(&mut self, x: f64, y: f64) {
        self.ptr = Some((x, y));
        if let Some(d) = self.pdrag.as_mut() {
            let (mx, my) = d.px.mm(x, y);
            let i = d.i;
            let tol = 16.0 / d.px.k;
            d.moved = true;
            let Some(p) = self.m.outputs.get(i).map(|o| o.plane) else { return };
            let others: Vec<[f64; 4]> = self.m.outputs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| o.plane).collect();
            let want = [mx - d.grab.0, my - d.grab.1, p[2], p[3]];
            self.m.outputs[i].plane = snap_plane(want, &others, tol);
            return;
        }
        if let Some(sl) = self.drag {
            self.slider_at(sl, x);
            return;
        }
        let l = self.layout();
        self.hot = l.nav.iter().position(|r| r.contains(x, y)).or_else(|| {
            l.rows.iter().any(|r| matches!(r.ctl, Ctl::Button(..)) && r.at.contains(x, y) && l.view.contains(x, y)).then_some(100)
        });
    }

    fn wheel(&mut self, v: f64) {
        let l = self.layout();
        let max = (l.total - l.view.h).max(0) as f32;
        let t = (self.scroll.target + (v * 4.0) as f32).clamp(0.0, max);
        self.scroll.to(t.round());
    }

    fn refresh(&mut self) {
        // The chosen glass place stays chosen though programs come and go.
        let key = self.m.places.get(self.place).map(|p| p.0.clone());
        self.m = fetch();
        if let Some(i) = key.and_then(|k| self.m.places.iter().position(|p| p.0 == k)) {
            self.place = i;
        } else if self.place >= self.m.places.len() {
            self.place = 0;
        }
    }
}

/// `resc-desk settings [look|displays|about]`.
pub fn run(args: &[String]) -> i32 {
    let page = match args.first().map(String::as_str) {
        Some("displays") | Some("monitors") => Page::Displays,
        Some("about") => Page::About,
        Some("sound") => Page::Sound,
        Some("bluetooth") | Some("bt") => Page::Bluetooth,
        Some("wallpaper") | Some("wallpapers") => Page::Wallpaper,
        Some("glass") => Page::Glass,
        Some("mouse") => Page::Mouse,
        Some("lcd") | Some("screen") => Page::Lcd,
        Some("rgb") | Some("lights") => Page::Rgb,
        _ => Page::Look,
    };
    crate::font::init();
    let mut win = match Window::open("Параметры", "resc.settings", 900, 620, (640, 420)) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("settings: {e}");
            return 1;
        }
    };
    let mut app = App {
        m: Model::default(),
        page,
        scroll: Spring::new(0.0, 0.22, 1.0),
        anims: Anims::default(),
        nav: Drop::at(PAGES.iter().position(|p| p.0 == page).unwrap_or(0) as f32),
        devs: [None, None],
        chs: [None; 20],
        wall_mon: 0,
        place: 0,
        app_mode: false,
        app_sel: String::new(),
        app_open: false,
        mbtn: 0,
        mlayer: 0,
        medit: Default::default(),
        medit_on: None,
        medit_err: None,
        hs: None,
        hs_want: (String::new(), String::new(), false),
        hs_err: None,
        hs_read: 0,
        hs_start: None,
        mpic: Default::default(),
        mon: String::new(),
        pdrag: None,
        ldrag: None,
        upd: Upd::Idle,
        upd_rx: None,
        page_t: Spring::new(1.0, 0.32, 1.0),
        drag: None,
        drag_val: 0.0,
        hot: None,
        ptr: None,
        w: win.w,
        h: win.h,
        walls: Vec::new(),
        thumbs: None,
        pulse: None,
        audio: Default::default(),
        pulse_err: None,
        bt: None,
        lcd: Default::default(),
        lcd_err: None,
        ch_open: None,
        shows: None,
        show_on: None,
        lights_left: false,
        show_read: 0,
    };
    app.refresh();
    let first = app.page;
    app.page = Page::About;
    app.set_page(first);
    let mut dirty = true;
    let mut last = sys::now_ns();
    // When the window was last drawn: at most 60 times a second. Every pointer move asks for a
    // picture, and a 240 Hz monitor would have one drawn (~13 ms of CPU each) and blurred under
    // by the desk 240 times a second — the whole desktop stutters while the mouse moves here.
    let mut last_draw = 0u64;
    let mut last_state = last;
    app.sync_anims();
    loop {
        let animating = app.animating();
        // Thumbnails coming in, or sound changing elsewhere: look again soon.
        let wait = if animating {
            16
        } else if app.thumbs.is_some() && app.page == Page::Wallpaper {
            50
        } else if app.upd_rx.is_some() {
            200
        } else if matches!(app.page, Page::Sound | Page::Bluetooth | Page::Net | Page::Rgb | Page::Lcd) {
            300
        } else {
            1000
        };
        // Asked to draw but drawn a moment ago: come back when the 60 Hz slot opens.
        let since = (sys::now_ns() - last_draw) / 1_000_000;
        let wait = if dirty && since < FRAME_MS { (FRAME_MS - since).max(1) as i32 } else { wait };
        let evs = match win.poll(wait) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("settings: {e}");
                return 1;
            }
        };
        for ev in evs {
            dirty = true;
            match ev {
                Ev::Resized => {
                    app.w = win.w;
                    app.h = win.h;
                    app.wheel(0.0);
                }
                Ev::Close => return 0,
                Ev::Motion(x, y) => {
                    if app.ptr.is_none() {
                        app.refresh();
                    }
                    app.motion(x, y);
                }
                Ev::Leave => {
                    app.ptr = None;
                    app.hot = None;
                }
                Ev::Button(0x110, true) => {
                    if let Some((x, y)) = app.ptr {
                        app.press(x, y);
                    }
                }
                Ev::Button(0x110, false) => app.release(),
                Ev::Button(..) => {}
                Ev::Wheel(v) => app.wheel(v),
                Ev::Key(k, true) if app.medit_key(k, win.mods(), &mut win) => {}
                Ev::Key(k, true) => {
                    let i = PAGES.iter().position(|p| p.0 == app.page).unwrap_or(0);
                    match k {
                        KEY_UP if i > 0 => app.set_page(PAGES[i - 1].0),
                        KEY_DOWN if i + 1 < PAGES.len() => app.set_page(PAGES[i + 1].0),
                        _ => {}
                    }
                }
                Ev::Key(..) | Ev::Mods(_) => {}
                _ => {}
            }
        }
        if app.upd_poll() {
            dirty = true;
        }
        if app.walls_poll() && app.page == Page::Wallpaper {
            dirty = true;
        }
        if crate::look::poll() {
            crate::icons::reset();
            dirty = true;
        }
        if app.page == Page::Sound && app.sound_poll() {
            dirty = true;
        }
        // A show starting or ending by itself, the screen's service coming up: read again each second.
        if matches!(app.page, Page::Rgb | Page::Lcd) && app.drag.is_none() && sys::now_ns().saturating_sub(app.show_read) > 1_000_000_000 {
            let before = (app.show_on.clone(), app.lights_left, app.lcd.clone());
            app.show_on = crate::minipanel::show_running();
            app.lights_left = crate::minipanel::lights_left();
            if app.page == Page::Lcd {
                app.lcd = crate::minipanel::read();
            }
            app.show_read = sys::now_ns();
            if before != (app.show_on.clone(), app.lights_left, app.lcd.clone()) {
                dirty = true;
            }
        }
        if app.bt.as_mut().map_or(false, |b| b.poll()) && app.page == Page::Bluetooth {
            dirty = true;
        }
        // The hotspot coming up (or going down elsewhere): read again each 1.5 s on its page.
        if app.page == Page::Net && app.medit_on.is_none() && sys::now_ns() - app.hs_read > 1_500_000_000 {
            let before = app.hs.clone();
            app.hs_refresh();
            if app.hs != before {
                dirty = true;
            }
        }
        // Monitors change elsewhere too (Win+P, plugged in): read them again now and then.
        if app.page == Page::Displays && app.pdrag.is_none() && app.ldrag.is_none() && app.drag.is_none() && sys::now_ns() - last_state > 1_000_000_000 {
            last_state = sys::now_ns();
            let (outs, mons, project) = (app.m.outputs.len(), app.m.mons.len(), app.m.project);
            let before: Vec<_> = app.m.mons.iter().map(|m| (m.name.clone(), m.on, m.w, m.h, m.mhz, m.rot, m.primary, m.mirror.clone())).collect();
            let planes: Vec<[f64; 4]> = app.m.outputs.iter().map(|o| o.plane).collect();
            let links = app.m.links.clone();
            app.refresh();
            let after: Vec<_> = app.m.mons.iter().map(|m| (m.name.clone(), m.on, m.w, m.h, m.mhz, m.rot, m.primary, m.mirror.clone())).collect();
            let planes2: Vec<[f64; 4]> = app.m.outputs.iter().map(|o| o.plane).collect();
            if outs != app.m.outputs.len() || mons != app.m.mons.len() || project != app.m.project || before != after || planes != planes2 || links != app.m.links {
                dirty = true;
            }
        }
        let now = sys::now_ns();
        let dt = ((now - last) as f64 / 1e9).min(0.05) as f32;
        last = now;
        app.sync_anims();
        if app.step_anims(dt) {
            dirty = true;
        }
        if dirty && win.ready() && (sys::now_ns() - last_draw) / 1_000_000 >= FRAME_MS {
            last_draw = sys::now_ns();
            win.draw(|cv| draw(&app, cv));
            dirty = false;
        }
    }
}

// ------------------------------------------------------------------ drawing

/// Straight-alpha color → premultiplied f32 RGBA.
fn rgba(r: f32, g: f32, b: f32, a: f32) -> [f32; 4] {
    [r * a, g * a, b * a, a]
}

fn white(a: f32) -> [f32; 4] {
    rgba(1.0, 1.0, 1.0, a)
}

fn pack(c: [f32; 4], k: f32) -> u32 {
    let q = |v: f32| ((v * k).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    (q(c[3]) << 24) | (q(c[0]) << 16) | (q(c[1]) << 8) | q(c[2])
}

/// erf (Abramowitz–Stegun 7.1.26), for box shadows.
fn erf(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let y = 1.0 - (((((1.061_405_4 * t - 1.453_152_1) * t) + 1.421_413_7) * t - 0.284_496_74) * t + 0.254_829_6) * t * (-x * x).exp();
    y.copysign(x)
}

/// A box in physical px (floats), Liquify's continuous corners.
#[derive(Clone, Copy)]
struct FBox {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
}

impl FBox {
    fn sd(&self, px: f32, py: f32) -> f32 {
        let hb = (self.w * 0.5, self.h * 0.5);
        sd_squircle((px - self.x - hb.0, py - self.y - hb.1), hb, self.r)
    }
    fn bounds(&self, grow: f32) -> Rect {
        Rect::from_edges((self.x - grow).floor() as i32, (self.y - grow).floor() as i32, (self.x + self.w + grow).ceil() as i32, (self.y + self.h + grow).ceil() as i32)
    }
}

/// kit.rs BoxStyle as the UI raster draws it: drop shadow (dy, CSS blur, color), fill,
/// CSS `inset 1px 1px 0 white(highlight)`, hairline border.
struct Look {
    fill: [f32; 4],
    shadow: Option<(f32, f32, [f32; 4])>,
    highlight: f32,
    border: Option<(f32, [f32; 4])>,
}

fn draw_box(cv: &mut Canvas, clip: Rect, b: FBox, look: &Look, s: f32) {
    let grow = look.shadow.map_or(1.0, |(dy, blur, _)| dy.abs() + blur * 1.5 + 1.0);
    let area = b.bounds(grow).intersect(&clip).intersect(&cv.bounds());
    for y in area.y..area.y1() {
        let row = y as usize * cv.stride;
        for x in area.x..area.x1() {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let sd = b.sd(px, py);
            let dst = &mut cv.px[row + x as usize];
            if let Some((dy, blur, c)) = look.shadow {
                // CSS blur radius B: a gaussian of sigma B / 2.
                let sigma = (blur * 0.5).max(0.5);
                let ss = b.sd(px, py - dy);
                let a = 0.5 * (1.0 - erf(ss / (sigma * std::f32::consts::SQRT_2)));
                let cover = (0.5 - sd).clamp(0.0, 1.0);
                let k = a * (1.0 - cover);
                if k > 0.002 {
                    *dst = blend(*dst, pack(c, k));
                }
            }
            let cov = (0.5 - sd).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            *dst = blend(*dst, pack(look.fill, cov));
            if look.highlight > 0.0 {
                let sd2 = b.sd(px - s, py - s);
                let band = 1.0 - (0.5 - sd2).clamp(0.0, 1.0);
                let k = look.highlight * band * cov;
                if k > 0.0 {
                    *dst = blend(*dst, pack(white(1.0), k));
                }
            }
            if let Some((bw, c)) = look.border {
                let inner = (0.5 - (sd + bw)).clamp(0.0, 1.0);
                let k = cov * (1.0 - inner);
                if k > 0.0 {
                    *dst = blend(*dst, pack(c, k));
                }
            }
        }
    }
}

/// kit.rs `glass_deep(14)` over the panel's glass: tint rgba(18, 18, 22, 0.55), hairline
/// border white(0.1), inset highlight 0.12.
fn card(cv: &mut Canvas, clip: Rect, xf: Xf, r: Rect) {
    let p = xf.r(r);
    let s = xf.scale as f32;
    let look = Look {
        fill: white(0.05),
        shadow: None,
        highlight: 0.08,
        border: Some((s, white(0.09))),
    };
    draw_box(cv, clip, FBox { x: p.x as f32, y: p.y as f32, w: p.w as f32, h: p.h as f32, r: 14.0 * s }, &look, s);
}

fn mix(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// settings.rs `switch(t, v)`: at `t` (0 off .. 1 on) moving at `v` per second, its top-left
/// at logical (`x`, `y`).
pub(crate) fn switch(cv: &mut Canvas, clip: Rect, xf: Xf, x: f32, y: f32, t: f32, v: f32) {
    let s = xf.scale as f32;
    let (ox, oy) = (xf.fx(x as f64) as f32, xf.fy(y as f64) as f32);
    let accent = { let a = accent_rgb(); rgba(a[0], a[1], a[2], 1.0) };
    let track = Look { fill: mix(white(0.16), accent, t), shadow: None, highlight: 0.0, border: None };
    draw_box(cv, clip, FBox { x: ox, y: oy, w: SWITCH_W * s, h: SWITCH_H * s, r: 13.0 * s }, &track, s);
    let stretch = (v.abs() * 1.6).min(9.0);
    let (kw, kh) = (KNOB + stretch, KNOB - stretch * 0.3);
    let cx = 3.0 + KNOB * 0.5 + t * (SWITCH_W - 6.0 - KNOB);
    let kx = (cx - kw * 0.5).clamp(3.0 - stretch * 0.25, SWITCH_W - 3.0 - kw + stretch * 0.25);
    let knob = Look { fill: white(1.0), shadow: Some((1.0 * s, 4.0 * s, rgba(0.0, 0.0, 0.0, 0.25))), highlight: 0.0, border: None };
    let b = FBox { x: ox + kx * s, y: oy + (SWITCH_H - kh) * 0.5 * s, w: kw * s, h: kh * s, r: kh * 0.5 * s };
    draw_box(cv, clip, b, &knob, s);
}

/// settings.rs `slider_card`'s bar: track white(0.12), the filled part in the accent, an
/// 18 px knob with its shadow.
pub(crate) fn slider(cv: &mut Canvas, clip: Rect, xf: Xf, bar: Rect, k: f32) {
    let s = xf.scale as f32;
    let k = k.clamp(0.0, 1.0);
    let (ox, oy) = (xf.fx(bar.x as f64) as f32, xf.fy(bar.y as f64) as f32);
    let iw = bar.w as f32;
    let ty = (SLIDER_H as f32 - 4.0) * 0.5;
    let flat = |fill| Look { fill, shadow: None, highlight: 0.0, border: None };
    draw_box(cv, clip, FBox { x: ox, y: oy + ty * s, w: iw * s, h: 4.0 * s, r: 2.0 * s }, &flat(white(0.12)), s);
    if k > 0.0 {
        let accent = { let a = accent_rgb(); rgba(a[0], a[1], a[2], 1.0) };
        draw_box(cv, clip, FBox { x: ox, y: oy + ty * s, w: iw * k * s, h: 4.0 * s, r: 2.0 * s }, &flat(accent), s);
    }
    let kx = (iw * k - SLIDER_KNOB * 0.5).clamp(0.0, iw - SLIDER_KNOB);
    let knob = Look { fill: white(1.0), shadow: Some((2.0 * s, 8.0 * s, rgba(0.0, 0.0, 0.0, 0.35))), highlight: 0.0, border: None };
    let b = FBox { x: ox + kx * s, y: oy + (SLIDER_H as f32 - SLIDER_KNOB) * 0.5 * s, w: SLIDER_KNOB * s, h: SLIDER_KNOB * s, r: SLIDER_KNOB * 0.5 * s };
    draw_box(cv, clip, b, &knob, s);
}

fn text_color(a: f32) -> u32 {
    crate::render::argb((a.clamp(0.0, 1.0) * 255.0 + 0.5) as u32, 255, 255, 255)
}

/// Between two straight-alpha ARGB colours.
fn lerp_argb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let (x, y) = ((a >> s) & 0xff, (b >> s) & 0xff);
        ((x as f32 + (y as f32 - x as f32) * t).round() as u32) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// A small pill button (Liquify `.btn`): white(0.08) fill, hairline, white(0.16) on hover.
pub(crate) fn button_pub(cv: &mut Canvas, clip: Rect, xf: Xf, r: Rect, label: &str, hot: bool) {
    button(cv, clip, xf, r, label, on(hot))
}

/// `hot`: 0 .. 1, the hover fading in.
fn button(cv: &mut Canvas, clip: Rect, xf: Xf, r: Rect, label: &str, hot: f32) {
    let p = xf.r(r);
    let s = xf.scale as f32;
    let look = Look { fill: white(0.08 + 0.08 * hot.clamp(0.0, 1.0)), shadow: None, highlight: 0.0, border: Some((s, white(0.12))) };
    draw_box(cv, clip, FBox { x: p.x as f32, y: p.y as f32, w: p.w as f32, h: p.h as f32, r: r.h as f32 * 0.5 * s }, &look, s);
    let tw = font::text_width_w(label, 13.0, font::W::Semi);
    font::draw_text_w(cv, clip, xf, r.x + (r.w - tw) / 2, r.y + 21, label, 13.0, text_color(1.0), r.w, font::W::Semi);
}

thread_local! {
    /// The background as last made: its size, accent and pixels (a glow worked out per pixel
    /// costs ~5 ms; it only changes with the window's size or the accent).
    static BG: std::cell::RefCell<(i32, i32, [u32; 3], Vec<u32>)> = std::cell::RefCell::new((0, 0, [0; 3], Vec::new()));
    /// Descriptions as wrapped to a width: laying the page out happens on every pointer move.
    static WRAPS: std::cell::RefCell<std::collections::HashMap<(String, i32), Vec<String>>> = Default::default();
}

fn wrap_desc(desc: &str, w: i32) -> Vec<String> {
    WRAPS.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(v) = c.get(&(desc.to_string(), w)) {
            return v.clone();
        }
        if c.len() > 512 {
            c.clear();
        }
        let v = crate::clipboard::wrap(desc, false, 6, |t| font::text_width(t, 13.0) > w);
        c.insert((desc.to_string(), w), v.clone());
        v
    })
}

/// The window's background: see-through, so the compositor's glass under the window shows
/// (a light violet-black veil with the accent glowing from the top left). Without glass the
/// compositor puts its solid frame colour under it.
fn background(cv: &mut Canvas, w: i32, h: i32) {
    let ac = accent_rgb();
    let key = ac.map(f32::to_bits);
    let (w, h) = (w.min(cv.w), h.min(cv.h));
    let hit = BG.with(|b| {
        let b = b.borrow();
        if (b.0, b.1, b.2) != (w, h, key) || b.3.len() != (w * h).max(0) as usize {
            return false;
        }
        for y in 0..h as usize {
            let row = y * cv.stride;
            cv.px[row..row + w as usize].copy_from_slice(&b.3[y * w as usize..(y + 1) * w as usize]);
        }
        true
    });
    if hit {
        return;
    }
    background_paint(cv, w, h, ac);
    BG.with(|b| {
        let mut b = b.borrow_mut();
        let mut v = Vec::with_capacity((w * h).max(0) as usize);
        for y in 0..h as usize {
            v.extend_from_slice(&cv.px[y * cv.stride..y * cv.stride + w as usize]);
        }
        *b = (w, h, key, v);
    });
}

fn background_paint(cv: &mut Canvas, w: i32, h: i32, ac: [f32; 3]) {
    let (gx, gy, gr) = (w as f32 * 0.15, -(h as f32) * 0.1, (w.max(h) as f32) * 0.9);
    for y in 0..h {
        let row = y as usize * cv.stride;
        let t = y as f32 / h.max(1) as f32;
        for x in 0..w {
            let dx = x as f32 - gx;
            let dy = y as f32 - gy;
            let g = (1.0 - (dx * dx + dy * dy).sqrt() / gr).max(0.0);
            let g = g * g * 0.16;
            // Premultiplied: a dark veil of alpha `a` plus the accent glow.
            // (The window's darkness is its glass's: «Стекло» → «Параметры».)
            let a = 0.10 + 0.06 * t + g;
            let r = 14.0 * 0.10 + g * ac[0] * 255.0;
            let gg = 12.0 * 0.10 + g * ac[1] * 255.0;
            let b = 20.0 * 0.10 + g * ac[2] * 255.0;
            let q = |v: f32| (v.round() as u32).min(255);
            cv.px[row + x as usize] = q(a * 255.0) << 24 | q(r) << 16 | q(gg) << 8 | q(b);
        }
    }
    // The page list sits on a slightly lighter strip.
    for y in 0..h {
        let row = y as usize * cv.stride;
        for x in 0..SIDE_W.min(w) {
            let p = &mut cv.px[row + x as usize];
            *p = blend(*p, argb(10, 255, 255, 255));
        }
    }
}

fn draw(app: &App, cv: &mut Canvas) {
    let xf = Xf::new(0, 0, 1.0);
    let clip = cv.bounds();
    background(cv, app.w, app.h);
    let l = app.layout();
    font::draw_text_w(cv, clip, xf, 24, 50, "Параметры", 22.0, text_color(1.0), SIDE_W - 30, font::W::Bold);
    for (i, r) in l.nav.iter().enumerate() {
        let hot = app.anims.get(AK::NavHot(i));
        if hot > 0.01 {
            cv.rrect(clip, xf.r(*r), xf.len(10), argb((16.0 * hot).round() as u32, 255, 255, 255));
        }
    }
    // The selection: a drop flowing from page to page, the accent bar inside it.
    if let Some(n0) = l.nav.first() {
        let step = (NAV_H + 4) as f32;
        let y0 = n0.y as f32 + app.nav.left.value * step;
        let y1 = n0.y as f32 + app.nav.right.value * step - 4.0;
        let sel = Rect::from_edges(n0.x, y0.round() as i32, n0.x1(), y1.round() as i32);
        if sel.h > 0 {
            cv.rrect(clip, xf.r(sel), xf.len(10), crate::look::accent_a(34));
            let bar = (sel.h - 22).max(4);
            cv.rrect(clip, xf.r(Rect::new(sel.x, sel.y + (sel.h - bar) / 2, 3, bar)), xf.len(1), crate::look::accent());
        }
    }
    for (i, r) in l.nav.iter().enumerate() {
        let (_, name, icon) = PAGES[i];
        let cover = app.nav.cover(i);
        let ic = Rect::new(r.x + 12, r.y + 10, 20, 20);
        crate::shell::draw_app_tile(cv, clip, xf, ic, icon, name);
        font::draw_text_w(cv, clip, xf, ic.x1() + 12, r.y + 25, name, 13.5, text_color(0.8 + 0.2 * cover), r.w - 50, font::W::Semi);
    }

    // A page coming in: drawn aside, then faded in rising a little.
    let t = app.page_t.value.clamp(0.0, 1.0);
    if t >= 0.999 {
        draw_page(app, cv, &l);
        return;
    }
    let (w, h) = (cv.w, cv.h);
    let mut buf = vec![0u32; (w * h).max(0) as usize];
    {
        let mut off = Canvas { px: &mut buf, w, h, stride: w as usize };
        draw_page(app, &mut off, &l);
    }
    let e = 1.0 - t;
    let dy = (e * e * 24.0).round() as i32;
    let alpha = (t * 255.0).round() as u32;
    let area = Rect::from_edges(SIDE_W, 0, w, h);
    cv.blit(area, Rect::new(0, dy, w, h), &buf, w as usize, Rect::new(0, 0, w, h), false, alpha);
}

/// The page's title, then the cards (scrolling, clipped to the view), then the scroll bar.
fn draw_page(app: &App, cv: &mut Canvas, l: &Layout) {
    let xf = Xf::new(0, 0, 1.0);
    let clip = cv.bounds();
    let title = PAGES.iter().find(|p| p.0 == app.page).map_or("", |p| p.1);
    font::draw_text_w(cv, clip, xf, SIDE_W + PAD, 50, title, 26.0, text_color(1.0), app.w - SIDE_W - 2 * PAD, font::W::Bold);
    let vclip = clip.intersect(&l.view);
    for row in &l.rows {
        if !row.card.inflate(2).overlaps(&vclip) {
            continue;
        }
        let c = row.card;
        card(cv, vclip, xf, c);
        let tx = c.x + CARD_PAD;
        let side_w = match row.ctl {
            Ctl::Switch(_) => SWITCH_W as i32 + GAP,
            Ctl::Button(..) => BTN_W + GAP,
            _ => 0,
        };
        let text_w = c.w - 2 * CARD_PAD - side_w;
        font::draw_text_w(cv, vclip, xf, tx, c.y + CARD_PAD + 15, &row.name, 15.0, text_color(1.0), text_w, font::W::Semi);
        if !row.value.is_empty() {
            let vw = font::text_width_w(&row.value, 14.0, font::W::Bold);
            font::draw_text_w(cv, vclip, xf, c.x1() - CARD_PAD - vw, c.y + CARD_PAD + 15, &row.value, 14.0, crate::look::accent(), vw + 4, font::W::Bold);
        }
        for (i, line) in row.desc.iter().enumerate() {
            font::draw_text(cv, vclip, xf, tx, c.y + CARD_PAD + 20 + 3 + 13 + i as i32 * DESC_LINE, line, 13.0, text_color(0.55), text_w);
        }
        match row.ctl {
            Ctl::Switch(sw) => {
                let sp = app.anims.spring(AK::Switch(sw));
                switch(cv, vclip, xf, row.at.x as f32, row.at.y as f32, sp.value, sp.velocity);
            }
            Ctl::Choice(ch) => {
                let all = app.opts(ch);
                let opts: Vec<String> = app.shown(ch).iter().map(|&i| all[i].clone()).collect();
                for i in 0..opts.len() {
                    let hot = app.anims.get(AK::ChHot(ch, i));
                    if hot > 0.01 {
                        cv.rrect(vclip, xf.r(dev_rect(row.at, i)), xf.len(10), argb((14.0 * hot).round() as u32, 255, 255, 255));
                    }
                }
                let drop = app.chs[ch.idx()];
                if let Some(d) = drop {
                    let r0 = dev_rect(row.at, 0);
                    let y0 = row.at.y as f32 + d.left.value * DEV_ROW as f32;
                    let y1 = row.at.y as f32 + d.right.value * DEV_ROW as f32 - 4.0;
                    let sel = Rect::from_edges(r0.x, y0.round() as i32, r0.x1(), y1.round() as i32);
                    if sel.h > 0 {
                        cv.rrect(vclip, xf.r(sel), xf.len(10), crate::look::accent_a(30));
                    }
                }
                for (i, name) in opts.iter().enumerate() {
                    let r = dev_rect(row.at, i);
                    let c = drop.map_or(0.0, |d| d.cover(i));
                    let (cx, cy) = (r.x as f32 + 20.0, r.y as f32 + r.h as f32 / 2.0);
                    cv.ring(vclip, crate::shell::phys(xf, cx, cy), 7.0, 1.5, lerp_argb(text_color(0.5), crate::look::accent(), c));
                    let dot = (7.0 * c).round() as i32;
                    if dot >= 1 {
                        cv.rrect(vclip, xf.r(Rect::new(cx as i32 - dot / 2, cy as i32 - dot / 2, dot, dot)), xf.len((dot + 1) / 2), crate::look::accent());
                    }
                    let name = crate::shell::ellipsize(name, 13.5, font::W::Semi, r.w - 60);
                    font::draw_text_w(cv, vclip, xf, r.x + 38, r.y + 23, &name, 13.5, text_color(0.8 + 0.2 * c), r.w - 60, font::W::Semi);
                }
                // A list that drops down: its arrow on the first row.
                if (matches!(ch, Ch::Place | Ch::App) || App::drops(ch)) && !opts.is_empty() {
                    let r = dev_rect(row.at, 0);
                    let (cx, cy) = (r.x1() as f32 - 22.0, r.y as f32 + r.h as f32 / 2.0);
                    let open = if App::drops(ch) { app.ch_open == Some(ch) } else { app.app_open };
                    let d = if open { -3.0 } else { 3.0 };
                    let p = |x: f32, y: f32| crate::shell::phys(xf, x, y);
                    let w = 1.6 * xf.scale as f32;
                    cv.line(vclip, p(cx - 5.0, cy - d * 0.5), p(cx, cy + d * 0.5), w, text_color(0.7));
                    cv.line(vclip, p(cx, cy + d * 0.5), p(cx + 5.0, cy - d * 0.5), w, text_color(0.7));
                }
            }
            Ctl::Bt(others) => draw_bt(app, cv, vclip, xf, row.at, others),
            Ctl::Devices(input) => {
                let devs = app.devices(input);
                for i in 0..devs.len() {
                    let hot = app.anims.get(AK::DevHot(input, i));
                    if hot > 0.01 {
                        cv.rrect(vclip, xf.r(dev_rect(row.at, i)), xf.len(10), argb((14.0 * hot).round() as u32, 255, 255, 255));
                    }
                }
                let drop = app.devs[input as usize];
                if let Some(d) = drop {
                    let r0 = dev_rect(row.at, 0);
                    let y0 = row.at.y as f32 + d.left.value * DEV_ROW as f32;
                    let y1 = row.at.y as f32 + d.right.value * DEV_ROW as f32 - 4.0;
                    let sel = Rect::from_edges(r0.x, y0.round() as i32, r0.x1(), y1.round() as i32);
                    if sel.h > 0 {
                        cv.rrect(vclip, xf.r(sel), xf.len(10), crate::look::accent_a(30));
                    }
                }
                for (i, dev) in devs.iter().enumerate() {
                    let r = dev_rect(row.at, i);
                    let c = drop.map_or(0.0, |d| d.cover(i));
                    let (cx, cy) = (r.x as f32 + 20.0, r.y as f32 + r.h as f32 / 2.0);
                    cv.ring(vclip, crate::shell::phys(xf, cx, cy), 7.0, 1.5, lerp_argb(text_color(0.5), crate::look::accent(), c));
                    let dot = (7.0 * c).round() as i32;
                    if dot >= 1 {
                        cv.rrect(vclip, xf.r(Rect::new(cx as i32 - dot / 2, cy as i32 - dot / 2, dot, dot)), xf.len((dot + 1) / 2), crate::look::accent());
                    }
                    let name = crate::shell::ellipsize(&dev.desc, 13.5, font::W::Semi, r.w - 60);
                    font::draw_text_w(cv, vclip, xf, r.x + 38, r.y + 23, &name, 13.5, text_color(0.8 + 0.2 * c), r.w - 60, font::W::Semi);
                }
            }
            Ctl::Walls => {
                let tiles = app.wall_tiles(row.at);
                for (i, (t, (path, thumb))) in tiles.iter().zip(&app.walls).enumerate() {
                    if !t.inflate(4).overlaps(&vclip) {
                        continue;
                    }
                    let sel = app.anims.get(AK::WallSel(i));
                    let hot = app.anims.get(AK::WallHot(i));
                    match thumb {
                        Some(px) => cv.blit(vclip, xf.r(*t), px, TW, Rect::new(0, 0, TW as i32, TH as i32), true, 255),
                        None => cv.rrect(vclip, xf.r(*t), xf.len(8), argb(24, 255, 255, 255)),
                    }
                    // Round the corners off with the card's colour is not possible on a
                    // see-through window: rings mark them instead. Hover and the choice fade
                    // in and out; the chosen one's ring grows out a little.
                    let a = |k: f32| (k.clamp(0.0, 1.0) * 255.0).round() as u32;
                    cv.rrect_stroke(vclip, xf.r(*t), xf.len(8), 1.0, 0xffffff, 36, 36);
                    if hot > 0.01 {
                        let k = a(hot * 0.55 * (1.0 - sel));
                        cv.rrect_stroke(vclip, xf.r(*t), xf.len(8), 2.0, 0xffffff, k, k);
                    }
                    if sel > 0.01 {
                        let grow = (2.0 * sel).round() as i32;
                        cv.rrect_stroke(vclip, xf.r(t.inflate(grow)), xf.len(8 + grow), 1.0 + 2.0 * sel.min(1.0), crate::look::accent() & 0xff_ffff, a(sel), a(sel));
                    }
                    let name = match path {
                        None => "Liquify (встроенные)".to_string(),
                        Some(p) => p.rsplit('/').next().unwrap_or(p).to_string(),
                    };
                    let name = crate::shell::ellipsize(&name, 12.0, font::W::Text, t.w);
                    font::draw_text(cv, vclip, xf, t.x, t.y1() + 17, &name, 12.0, text_color(0.6 + 0.4 * sel.clamp(0.0, 1.0)), t.w);
                }
            }
            Ctl::Plane => {
                use crate::cables;
                use crate::layout::Side;
                let px = app.plane_xf(row.at);
                cv.rrect(vclip, xf.r(row.at), xf.len(12), argb(70, 4, 3, 10));
                let sel = app.sel_mon().map(|m| m.name.clone());
                let pp = |p: (f64, f64)| (xf.fx(p.0) as f32, xf.fy(p.1) as f32);
                let s = xf.scale as f32;
                let target = app.ldrag.and_then(|l| app.ptr.and_then(|(x, y)| app.m.outputs.iter().rposition(|o| px.r(o.plane).contains(x, y)).filter(|t| *t != l.i)));
                // The screens: a dark bezel, the picture as a wallpaper would light it.
                for (i, o) in app.m.outputs.iter().enumerate() {
                    let r = px.r(o.plane).inflate(-2);
                    let chosen = sel.as_deref() == Some(o.name.as_str());
                    let dragged = app.pdrag.map_or(false, |d| d.i == i);
                    cv.rrect(vclip, xf.r(r), xf.len(7), argb(255, 7, 6, 12));
                    let scr = xf.r(r.inflate(-3));
                    cv.vgradient(vclip, scr, argb(255, 88, 48, 190), argb(255, 30, 42, 140));
                    if chosen || dragged {
                        cv.fill(vclip, scr, argb(if dragged { 60 } else { 34 }, 255, 255, 255));
                    }
                    let (sc, a) = if target == Some(i) { (0x9ed8ff, 255) } else if chosen { (crate::look::accent_light(0.35) & 0xff_ffff, 255) } else { (0xffffff, 40) };
                    cv.rrect_stroke(vclip, xf.r(r), xf.len(7), if chosen || target == Some(i) { 2.0 } else { 1.0 }, sc, a, a);
                    let n = app.m.mons.iter().position(|m| m.name == o.name).map_or(i + 1, |k| k + 1).to_string();
                    let size = (r.h as f32 * 0.32).clamp(14.0, 34.0);
                    let nw = font::text_width_w(&n, size, font::W::Bold);
                    font::draw_text_w(cv, vclip, xf, r.x + (r.w - nw) / 2, r.y + r.h / 2 + (size * 0.25) as i32, &n, size, text_color(0.95), r.w, font::W::Bold);
                    if r.h > 60 && r.w > 70 {
                        let label = crate::shell::ellipsize(&format!("{}  {}×{}", o.name, o.pw, o.ph), 11.5, font::W::Text, r.w - 12);
                        let lw = font::text_width(&label, 11.5);
                        font::draw_text(cv, vclip, xf, r.x + (r.w - lw) / 2, r.y1() - 10, &label, 11.5, text_color(0.75), r.w - 12);
                    }
                    if app.m.mons.iter().any(|m| m.name == o.name && m.primary) && app.m.mons.len() > 1 && r.h > 50 {
                        let pill = Rect::new(r.x + 8, r.y + 8, 70, 20);
                        cv.rrect(vclip, xf.r(pill), xf.len(10), argb(110, 0, 0, 0));
                        let tw = font::text_width_w("основной", 11.0, font::W::Semi);
                        font::draw_text_w(cv, vclip, xf, pill.x + (pill.w - tw) / 2, pill.y + 14, "основной", 11.0, text_color(0.95), pill.w, font::W::Semi);
                    }
                }
                // Where the pointer crosses on its own: the seam lights up (the desk's own rules).
                let qs = app.map_screens(&px);
                let lrs: Vec<Rect> = app.m.outputs.iter().map(|o| o.lr).collect();
                if app.pdrag.is_none() && lrs.iter().all(|r| !r.is_empty()) {
                    for (i, side, a, b) in crate::layout::auto_passages(&lrs) {
                        let Some(q) = qs.get(i) else { continue };
                        let (p0, p1) = (pp(q.at(side, a + 0.01)), pp(q.at(side, b - 0.01)));
                        cv.line(vclip, p0, p1, 8.0 * s, argb(60, 158, 216, 255));
                        cv.line(vclip, p0, p1, 2.4 * s, argb(255, 158, 216, 255));
                    }
                }
                // The passages.
                let hot = app.ptr.filter(|_| app.ldrag.is_none() && app.pdrag.is_none()).and_then(|(x, y)| app.cable_at(&px, x, y));
                let (cs, _) = app.cables(&px);
                for (k, c) in cs.iter().enumerate() {
                    let Some(c) = c else { continue };
                    let h = hot == Some(k);
                    draw_one(app, cv, vclip, xf, c, false, h);
                    if h {
                        let b = cables::x_spot(c);
                        let cc = pp(b);
                        let rr = UNLINK_R as f32 * s;
                        cv.rrect(vclip, Rect::new((cc.0 - rr).round() as i32, (cc.1 - rr).round() as i32, (2.0 * rr).round() as i32, (2.0 * rr).round() as i32), rr.round() as i32, argb(255, 217, 71, 92));
                        let k = 3.6 * s;
                        cv.line(vclip, (cc.0 - k, cc.1 - k), (cc.0 + k, cc.1 + k), 1.8 * s, 0xffff_ffff);
                        cv.line(vclip, (cc.0 - k, cc.1 + k), (cc.0 + k, cc.1 - k), 1.8 * s, 0xffff_ffff);
                    }
                }
                // The ports on the monitor under the pointer (or the one drawn from).
                let knobs_on = match app.ldrag {
                    Some(l) => Some(l.i),
                    None if app.pdrag.is_none() => app.ptr.and_then(|(x, y)| app.knob_owner(&px, x, y)),
                    None => None,
                };
                if let Some(i) = knobs_on {
                    let r = px.r(app.m.outputs[i].plane).inflate(-2);
                    let under = app.ptr.and_then(|(x, y)| app.knob_at(&px, x, y));
                    for side in Side::ALL {
                        let on = under == Some((i, side)) || app.ldrag.is_some_and(|l| l.side == side);
                        let fill = if on { crate::look::accent() } else { argb(255, 27, 22, 40) };
                        plug(cv, vclip, xf, knob(r, side), side, if on { 30.0 } else { 24.0 }, if on { 11.0 } else { 9.0 }, fill, crate::look::accent_light(0.2), true);
                    }
                }
                // The passage being drawn: hanging from the port, or laid to the monitor under the pointer.
                if let (Some(l), Some((x, y))) = (app.ldrag, app.ptr) {
                    let r = px.r(app.m.outputs[l.i].plane).inflate(-2);
                    match target {
                        Some(t) => {
                            let at = |n: &str| app.m.outputs.iter().position(|o| o.name == n).unwrap_or(usize::MAX);
                            let mut links: Vec<(usize, Side, usize)> = app.m.links.iter().map(|(a, s, b)| (at(a), *s, at(b))).collect();
                            links.push((l.i, l.side, t));
                            let (cs, _) = cables::plan(&qs, &links, &|i, s| crate::layout::free_parts(&lrs, i, s));
                            if let Some(Some(c)) = cs.last() {
                                draw_one(app, cv, vclip, xf, c, true, false);
                            }
                        }
                        None => draw_cable(cv, vclip, xf, &cables::sag(knob(r, l.side), (x, y), l.side), l.side, (true, false), true, false),
                    }
                }
            }
            Ctl::Slider(sl) => slider(cv, vclip, xf, row.at, app.anims.get(AK::Slider(sl))),
            Ctl::Button(_, label) => button(cv, vclip, xf, row.at, label, app.anims.get(AK::Btn)),
            Ctl::MousePic => {
                use crate::mousepic as mp;
                let (sq, _, labels) = App::mpic_geom(row.at);
                let chosen = crate::mousebind::BUTTONS.get(app.mbtn).map(|b| b.0);
                let sel = mp::PARTS.iter().find(|p| p.bind.is_some() && p.bind == chosen).map(|p| p.id);
                let size = (PIC_H as f64 * xf.scale).round() as usize;
                let mut cache = app.mpic.borrow_mut();
                if cache.as_ref().map_or(true, |c| c.0 != sel || c.1 != size) {
                    let px = crate::svg::render(&mp::svg(sel, crate::look::accent() & 0xff_ffff), size).unwrap_or_default();
                    *cache = Some((sel, size, px));
                }
                if let Some((_, n, px)) = cache.as_ref().filter(|c| c.2.len() == c.1 * c.1) {
                    let dst = xf.r(sq);
                    cv.blit(vclip, Rect::new(dst.x, dst.y, *n as i32, *n as i32), px, *n, Rect::new(0, 0, *n as i32, *n as i32), false, 255);
                }
                let pt = |p: (f32, f32)| {
                    let r = xf.r(Rect::new(p.0.round() as i32, p.1.round() as i32, 1, 1));
                    (r.x as f32, r.y as f32)
                };
                for (i, r, start, end) in &labels {
                    let p = &mp::PARTS[*i];
                    let on = p.id == sel.unwrap_or("");
                    let ink = if on { crate::look::accent() } else { 0x80ff_ffff };
                    // Leader: level out of the label, then to the button.
                    let elbow = (if p.left { start.0 + 10.0 } else { start.0 - 10.0 }, start.1);
                    cv.line(vclip, pt(*start), pt(elbow), xf.scale as f32, ink);
                    cv.line(vclip, pt(elbow), pt(*end), xf.scale as f32, ink);
                    let dot = xf.r(Rect::new(end.0 as i32 - 2, end.1 as i32 - 2, 5, 5));
                    cv.rrect(vclip, dot, xf.len(2), ink);
                    let act = match p.bind.and_then(|n| crate::mousebind::BUTTONS.iter().position(|b| b.0 == n)) {
                        Some(b) => App::mact_label(&app.mbind(b, app.mlayer)),
                        None => "DPI — в самой мыши".to_string(),
                    };
                    let (name_c, act_c) = if on { (text_color(1.0), crate::look::accent()) } else if p.bind.is_some() { (text_color(0.9), text_color(0.6)) } else { (text_color(0.45), text_color(0.35)) };
                    let w1 = font::text_width_w(p.label, 13.0, font::W::Semi).min(r.w);
                    let act = crate::shell::ellipsize(&act, 12.0, font::W::Text, r.w);
                    let w2 = font::text_width(&act, 12.0).min(r.w);
                    let (x1, x2) = if p.left { (r.x1() - w1, r.x1() - w2) } else { (r.x, r.x) };
                    font::draw_text_w(cv, vclip, xf, x1, r.y + 14, p.label, 13.0, name_c, r.w, font::W::Semi);
                    font::draw_text(cv, vclip, xf, x2, r.y + 31, &act, 12.0, act_c, r.w);
                }
            }
            Ctl::Edit(f) => {
                let r = Rect::new(row.at.x, row.at.y, row.at.w, EDIT_H - 6);
                let p = xf.r(r);
                let s = xf.scale as f32;
                let typing = app.medit_on == Some(f);
                let border = if typing { { let [r, g, b] = accent_rgb(); Some((s * 1.5, rgba(r, g, b, 0.9))) } } else { Some((s, white(0.12))) };
                let look = Look { fill: white(if typing { 0.10 } else { 0.06 }), shadow: None, highlight: 0.0, border };
                draw_box(cv, vclip, FBox { x: p.x as f32, y: p.y as f32, w: p.w as f32, h: p.h as f32, r: 10.0 * s }, &look, s);
                let base = r.y + r.h / 2 + 5;
                if typing {
                    app.medit.draw(cv, vclip, xf, r.x + 12, base, r.w - 24, 13.5, text_color(1.0), font::W::Text);
                } else {
                    let cur = match f {
                        Fld::Mouse => app.mbind(app.mbtn, app.mlayer),
                        Fld::HsName => app.hs_want.0.clone(),
                        Fld::HsPass => app.hs_want.1.clone(),
                    };
                    font::draw_text(cv, vclip, xf, r.x + 12, base, &cur, 13.5, text_color(0.7), r.w - 24);
                }
            }
            Ctl::None => {}
        }
    }
    // Scroll bar.
    let v = l.view;
    if l.total > v.h {
        let th = (v.h * v.h / l.total).max(24);
        let ty = v.y + (v.h - th) * app.scroll.value.round() as i32 / (l.total - v.h).max(1);
        cv.rrect(clip, Rect::new(app.w - 8, ty, 4, th), 2, argb(70, 255, 255, 255));
    }
}

/// A Bluetooth list: each device with its state on the right; paired ones also «Удалить».
fn draw_bt(app: &App, cv: &mut Canvas, vclip: Rect, xf: Xf, at: Rect, others: bool) {
    let Some(st) = app.bt.as_ref().map(|b| &b.state) else { return };
    for (i, d) in app.bt_devs(others).iter().enumerate() {
        let r = dev_rect(at, i);
        let hot = app.ptr.map_or(false, |(x, y)| r.contains(x, y));
        if hot {
            cv.rrect(vclip, xf.r(r), xf.len(10), argb(14, 255, 255, 255));
        }
        let busy = st.busy.as_ref().filter(|(p, _)| *p == d.path).map(|(_, w)| *w);
        let (cx, cy) = (r.x as f32 + 20.0, r.y as f32 + r.h as f32 / 2.0);
        let lit = d.connected || busy.is_some();
        cv.ring(vclip, crate::shell::phys(xf, cx, cy), 7.0, 1.5, if lit { crate::look::accent() } else { text_color(0.5) });
        if d.connected {
            cv.rrect(vclip, xf.r(Rect::new(cx as i32 - 3, cy as i32 - 3, 7, 7)), xf.len(4), crate::look::accent());
        }
        let status = match busy {
            Some(w) => w.to_string(),
            None if d.connected => match d.battery {
                Some(b) => format!("Подключено · {b} %"),
                None => "Подключено".into(),
            },
            None if d.paired => "Не подключено".into(),
            None => d.kind().into(),
        };
        let right = if others { 12 } else { BT_FORGET_W };
        let sw = font::text_width(&status, 12.5);
        let name_w = (r.w - 38 - right - sw - 16).max(40);
        // Two devices with one name (earbuds, a second unit): the address's end tells them apart.
        let twin = st.devices.iter().filter(|o| o.name == d.name).count() > 1;
        let label = match (d.name.is_empty(), twin) {
            (true, _) => d.addr.clone(),
            (false, true) => format!("{} · {}", d.name, d.addr.get(12..).unwrap_or(&d.addr)),
            (false, false) => d.name.clone(),
        };
        let name = crate::shell::ellipsize(&label, 13.5, font::W::Semi, name_w);
        font::draw_text_w(cv, vclip, xf, r.x + 38, r.y + 23, &name, 13.5, text_color(0.9), name_w, font::W::Semi);
        let sc = if lit { crate::look::accent() } else { text_color(0.55) };
        font::draw_text(cv, vclip, xf, r.x1() - right - sw, r.y + 23, &status, 12.5, sc, sw + 4);
        if !others {
            let fx = r.x1() - BT_FORGET_W + 14;
            let fhot = app.ptr.map_or(false, |(x, y)| r.contains(x, y) && x >= (r.x1() - BT_FORGET_W) as f64);
            font::draw_text(cv, vclip, xf, fx, r.y + 23, "Удалить", 12.5, text_color(if fhot { 0.95 } else { 0.4 }), BT_FORGET_W);
        }
    }
}

/// A hotspot's first password: 10 letters and digits (no look-alikes), from /dev/urandom.
fn random_password() -> String {
    const ABC: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut b = [0u8; 10];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut b);
    }
    b.iter().map(|x| ABC[*x as usize % ABC.len()] as char).collect()
}
