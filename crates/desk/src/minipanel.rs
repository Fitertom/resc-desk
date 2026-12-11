//! «Мини-экран» and «Подсветка» in settings: a cooler / case LCD driven by hongtai-panel
//! (its config file and its user service), and light shows played by `edit-lights`
//! (a video on that screen with the RGB, keyboard, LED strip and monitors in sync).
//!
//! Both are outside programs; this only reads and writes what they expose. hongtai-panel's
//! config is JSON written by Python with `indent=2`, one top-level key per line, so the keys
//! set here are found and replaced line by line (no JSON library in resc-desk).

use std::path::PathBuf;
use std::process::{Command, Stdio};

fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into()))
}

fn config_path() -> PathBuf {
    std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".config")).join("hongtai-panel/config.json")
}

/// The modes offered: what hongtai-panel's config has for each (mode, and for «display»
/// whether the picture list is used).
pub const MODES: [(&str, &str); 5] = [
    ("desk", "Второй монитор"),
    ("media", "Картинки и видео"),
    ("stats", "Датчики"),
    ("music", "Визуализатор музыки"),
    ("mirror", "Повтор экрана"),
];
pub const FPS: [i32; 3] = [15, 30, 60];
pub const ROTS: [i32; 4] = [0, 90, 180, 270];
pub const LAYOUTS: [(&str, &str); 2] = [("gauges", "Круговые шкалы"), ("compact", "Компактно")];
pub const FITS: [(&str, &str); 3] = [("cover", "Заполнить"), ("contain", "Вписать"), ("stretch", "Растянуть")];
pub const VIS: [&str; 14] = ["bars", "peaks", "mirror", "radial", "geyser", "matrix", "flame", "heartbeat", "wave", "lissajous", "retro", "redsector", "yinyang", "scope"];

#[derive(Clone, Default, PartialEq)]
pub struct Lcd {
    /// The config file is there (hongtai-panel installed and set up).
    pub present: bool,
    /// The panel is plugged in (its serial device by id).
    pub plugged: bool,
    /// The service runs.
    pub running: bool,
    pub mode: String,
    pub overlay: bool,
    pub layout: String,
    pub fps: i32,
    pub brightness: i32,
    pub fit: String,
    pub visualizer: String,
    pub rotation: i32,
    pub media: Vec<String>,
}

impl Lcd {
    /// Which of `MODES` this is.
    pub fn mode_idx(&self) -> usize {
        let key = match self.mode.as_str() {
            "display" if !self.media.is_empty() => "media",
            "display" => "stats",
            m => m,
        };
        MODES.iter().position(|(k, _)| *k == key).unwrap_or(2)
    }
}

fn top_lines(text: &str) -> impl Iterator<Item = (&str, &str)> {
    // `  "key": value,` — exactly two spaces: a top-level key.
    text.lines().filter_map(|l| {
        let r = l.strip_prefix("  \"")?;
        if r.starts_with(' ') {
            return None;
        }
        let (k, v) = r.split_once("\": ")?;
        Some((k, v.trim_end_matches(',')))
    })
}

fn unquote(v: &str) -> String {
    let s = v.trim().trim_start_matches('"').trim_end_matches('"');
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let h: String = it.by_ref().take(4).collect();
                let mut u = u32::from_str_radix(&h, 16).unwrap_or(0xfffd);
                // A surrogate pair: the low half follows as \uXXXX.
                if (0xd800..0xdc00).contains(&u) && it.peek() == Some(&'\\') {
                    let save: Vec<char> = it.clone().take(6).collect();
                    if save.len() == 6 && save[1] == 'u' {
                        let lo = u32::from_str_radix(&save[2..].iter().collect::<String>(), 16).unwrap_or(0);
                        if (0xdc00..0xe000).contains(&lo) {
                            u = 0x10000 + ((u - 0xd800) << 10) + (lo - 0xdc00);
                            for _ in 0..6 {
                                it.next();
                            }
                        }
                    }
                }
                out.push(char::from_u32(u).unwrap_or('\u{fffd}'));
            }
            Some(c) => out.push(c),
            None => {}
        }
    }
    out
}

fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// The strings of a JSON array that starts at `key` (one line or spread over several).
fn array(text: &str, key: &str) -> Vec<String> {
    let Some(at) = text.find(&format!("\n  \"{key}\": [")) else { return Vec::new() };
    let rest = &text[at..];
    let open = rest.find('[').unwrap_or(0);
    let mut out = Vec::new();
    let (mut cur, mut inq, mut esc) = (String::new(), false, false);
    for c in rest[open + 1..].chars() {
        if inq {
            cur.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                inq = false;
                out.push(unquote(&cur));
                cur.clear();
            }
        } else if c == '"' {
            inq = true;
            cur.push(c);
        } else if c == ']' {
            break;
        }
    }
    out
}

pub fn read() -> Lcd {
    let plugged = std::fs::read_dir("/dev/serial/by-id")
        .map(|d| d.flatten().any(|e| e.file_name().to_string_lossy().contains("HONGTAI")))
        .unwrap_or(false);
    let running = Command::new("systemctl").args(["--user", "is-active", "--quiet", "hongtai-panel"]).status().map_or(false, |s| s.success());
    let Ok(text) = std::fs::read_to_string(config_path()) else {
        return Lcd { plugged, running, ..Default::default() };
    };
    let mut l = Lcd { present: true, plugged, running, mode: "display".into(), overlay: true, layout: "gauges".into(), fps: 15, brightness: 80, fit: "cover".into(), visualizer: "bars".into(), rotation: 180, media: Vec::new() };
    for (k, v) in top_lines(&text) {
        match k {
            "mode" => l.mode = unquote(v),
            "overlay" => l.overlay = v.trim() == "true",
            "layout" => l.layout = unquote(v),
            "fps" => l.fps = v.trim().parse().unwrap_or(15),
            "brightness" => l.brightness = v.trim().parse().unwrap_or(80),
            "fit" => l.fit = unquote(v),
            "visualizer" => l.visualizer = unquote(v),
            "rotation" => l.rotation = v.trim().parse().unwrap_or(180),
            _ => {}
        }
    }
    l.media = array(&text, "media_paths");
    l
}

/// Replace (or add) top-level keys; `vals` are JSON values as text.
fn set_keys(text: &str, vals: &[(&str, String)]) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut done = vec![false; vals.len()];
    // The rest of an array being replaced: its line in `lines`, skipped up to its closing line,
    // which tells whether a comma follows.
    let mut skip_array: Option<usize> = None;
    for l in text.lines() {
        if let Some(at) = skip_array {
            if l.starts_with("  ]") || l.starts_with("  }") {
                if l.trim_end().ends_with(',') {
                    lines[at].push(',');
                }
                skip_array = None;
            }
            continue;
        }
        let key = l.strip_prefix("  \"").and_then(|r| (!r.starts_with(' ')).then_some(r)).and_then(|r| r.split_once("\": ")).map(|(k, _)| k);
        if let Some(i) = key.and_then(|k| vals.iter().position(|(vk, _)| *vk == k)) {
            let opens = l.trim_end().ends_with('[') || l.trim_end().ends_with('{');
            let comma = if !opens && l.trim_end().ends_with(',') { "," } else { "" };
            if opens {
                skip_array = Some(lines.len());
            }
            lines.push(format!("  \"{}\": {}{comma}", vals[i].0, vals[i].1));
            done[i] = true;
            continue;
        }
        lines.push(l.to_string());
    }
    // Keys not there yet go first, after the opening brace.
    let mut extra: Vec<String> = vals.iter().zip(&done).filter(|(_, d)| !**d).map(|((k, v), _)| format!("  \"{k}\": {v},")).collect();
    if !extra.is_empty() {
        let at = lines.iter().position(|l| l.trim() == "{").map_or(0, |i| i + 1);
        if lines.len() <= at + 1 {
            // An empty object: the last key has no comma.
            if let Some(l) = extra.last_mut() {
                l.pop();
            }
        }
        for (j, l) in extra.into_iter().enumerate() {
            lines.insert(at + j, l);
        }
    }
    let mut s = lines.join("\n");
    s.push('\n');
    s
}

fn json_array(v: &[String]) -> String {
    format!("[{}]", v.iter().map(|s| quote(s)).collect::<Vec<_>>().join(", "))
}

/// Writes `vals` into the config and restarts the service so it takes them (unless a light
/// show holds the screen: it starts the service again itself when it ends).
fn write(vals: &[(&str, String)]) -> Result<(), String> {
    let p = config_path();
    let text = std::fs::read_to_string(&p).unwrap_or_else(|_| "{\n}\n".into());
    let new = set_keys(&text, vals);
    let tmp = p.with_extension("tmp");
    std::fs::create_dir_all(p.parent().unwrap_or(&p)).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, new).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    if show_running().is_none() {
        let _ = Command::new("systemctl").args(["--user", "restart", "hongtai-panel"]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    Ok(())
}

/// The mode `MODES[i]`. «Датчики» keeps the picture list aside (under a key of ours that
/// hongtai-panel ignores) and «Картинки и видео» brings it back.
pub fn set_mode(cur: &Lcd, i: usize) -> Result<(), String> {
    let text = std::fs::read_to_string(config_path()).unwrap_or_default();
    let kept = array(&text, "resc_media_kept");
    match MODES[i].0 {
        "stats" => {
            let mut v = vec![("mode", quote("display")), ("overlay", "true".into()), ("media_paths", "[]".into())];
            if !cur.media.is_empty() {
                v.push(("resc_media_kept", json_array(&cur.media)));
            }
            write(&v)
        }
        "media" => {
            let media = if cur.media.is_empty() { kept } else { cur.media.clone() };
            write(&[("mode", quote("display")), ("media_paths", json_array(&media))])
        }
        k => write(&[("mode", quote(k))]),
    }
}

pub fn set_num(key: &str, v: i32) -> Result<(), String> {
    write(&[(key, v.to_string())])
}

pub fn set_str(key: &str, v: &str) -> Result<(), String> {
    write(&[(key, quote(v))])
}

pub fn set_bool(key: &str, v: bool) -> Result<(), String> {
    write(&[(key, v.to_string())])
}

/// hongtai-panel's own window (pictures and videos, themes).
pub fn open_gui() {
    let _ = Command::new("setsid").args(["-f", "hongtai-panel", "gui"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

// ------------------------------------------------------------------ light shows

fn edit_lights() -> PathBuf {
    home().join(".local/bin/edit-lights")
}

fn cache() -> PathBuf {
    home().join(".cache/edit-lights")
}

#[derive(Clone, PartialEq)]
pub struct Show {
    pub name: String,
    pub title: String,
    pub desc: String,
    pub video: String,
    pub has_video: bool,
}

/// None: `edit-lights` is not installed.
pub fn shows() -> Option<Vec<Show>> {
    let exe = edit_lights();
    if !exe.exists() {
        return None;
    }
    let out = Command::new(&exe).arg("--list").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    Some(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                (f.len() >= 5).then(|| Show { name: f[0].into(), title: f[1].into(), desc: f[2].into(), video: f[3].into(), has_video: f[4] == "1" })
            })
            .collect(),
    )
}

/// The show playing now (its name), if its process is alive.
pub fn show_running() -> Option<String> {
    let from_file = (|| {
        let s = std::fs::read_to_string(cache().join("running")).ok()?;
        let (pid, name) = s.split_once('\t')?;
        let pid: i32 = pid.trim().parse().ok()?;
        std::path::Path::new(&format!("/proc/{pid}")).exists().then(|| name.trim().to_string())
    })();
    // The file can be stale (a second start overwrote it and died): then look at the processes.
    from_file.or_else(player)
}

/// The show an `edit_lights.py --play NAME` process is playing, if one is alive.
fn player() -> Option<String> {
    for e in std::fs::read_dir("/proc").ok()?.flatten() {
        let Ok(argv) = std::fs::read(e.path().join("cmdline")) else { continue };
        let argv: Vec<&[u8]> = argv.split(|&b| b == 0).collect();
        if !argv.iter().take(3).any(|a| a.ends_with(b"edit_lights.py")) {
            continue;
        }
        if let Some(i) = argv.iter().position(|a| *a == b"--play") {
            if let Some(n) = argv.get(i + 1) {
                return Some(String::from_utf8_lossy(n).into_owned());
            }
        }
    }
    None
}

/// A show ended badly earlier and the lights were left in its colours.
pub fn lights_left() -> bool {
    cache().join("baseline.json").exists() && show_running().is_none()
}

/// Plays `name` round and round, in its own session (it outlives these settings).
pub fn play(name: &str) {
    let log = std::fs::File::create(cache().join("last.log")).ok();
    let (o, e) = match log.and_then(|f| f.try_clone().ok().map(|g| (f, g))) {
        Some((f, g)) => (Stdio::from(f), Stdio::from(g)),
        None => (Stdio::null(), Stdio::null()),
    };
    let _ = Command::new("setsid").arg("-f").arg(edit_lights()).args(["--play", name]).stdin(Stdio::null()).stdout(o).stderr(e).status();
}

/// Stops the show; the lights, screens and sound go back as they were. Takes ~2 s, so it
/// runs off the settings' thread.
pub fn stop() {
    let exe = edit_lights();
    std::thread::spawn(move || {
        let _ = Command::new(exe).arg("--stop").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    });
}

/// Puts back lights a broken show left in its colours.
pub fn restore() {
    let exe = edit_lights();
    std::thread::spawn(move || {
        let _ = Command::new(exe).arg("--restore").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: &str = "{\n  \"mode\": \"display\",\n  \"overlay\": true,\n  \"fps\": 60,\n  \"media_paths\": [\n    \"/home/u/\\u0432\\u0438\\u0434\\u0435\\u043e.mp4\",\n    \"/a \\\"b\\\".png\"\n  ],\n  \"theme\": {\n    \"background\": \"#080a10\",\n    \"arcs\": [\n      \"cpu\"\n    ]\n  },\n  \"rotation\": 180\n}\n";

    #[test]
    fn reads_keys_and_arrays() {
        let v: Vec<_> = top_lines(CFG).collect();
        assert!(v.contains(&("fps", "60")));
        assert!(!v.iter().any(|(k, _)| *k == "background"), "nested keys are not top-level");
        assert_eq!(array(CFG, "media_paths"), vec!["/home/u/видео.mp4".to_string(), "/a \"b\".png".to_string()]);
    }

    #[test]
    fn sets_replaces_arrays_and_adds() {
        let s = set_keys(CFG, &[("fps", "30".into()), ("media_paths", "[]".into()), ("brightness", "40".into())]);
        assert!(s.contains("  \"fps\": 30,\n"));
        assert!(s.contains("  \"media_paths\": [],\n  \"theme\": {"), "{s}");
        assert!(s.contains("{\n  \"brightness\": 40,\n"));
        assert!(s.contains("      \"cpu\"\n"), "nested arrays untouched");
        assert!(s.ends_with("  \"rotation\": 180\n}\n"));
        let back = set_keys(&s, &[("media_paths", json_array(&["/x/видео.mp4".into()]))]);
        assert_eq!(array(&back, "media_paths"), vec!["/x/видео.mp4".to_string()]);
    }
}
