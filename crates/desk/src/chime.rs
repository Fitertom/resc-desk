//! The system's sound, synthesized here (no sound files): the notification chime for
//! programs' toasts (toast.rs), two short rising glass notes with a small reverb. 16-bit
//! stereo at `RATE`, played through our PulseAudio client on a thread of its own, so the
//! event loop never waits for the sound server. (No start-up sound.)
//!
//! `resc-desk sound play notify` plays it, `resc-desk sound wav notify FILE` writes it out;
//! `RESC_SOUNDS=0` or «Параметры» → «Звук» → «Звук уведомлений» turns it off.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};

pub const RATE: u32 = 48000;
const SR: f32 = RATE as f32;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sound {
    Notify,
}

impl Sound {
    pub fn parse(s: &str) -> Option<Sound> {
        match s {
            "notify" | "notification" => Some(Sound::Notify),
            _ => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Sound::Notify => "message-new-instant",
        }
    }
}

static ON: AtomicBool = AtomicBool::new(true);
/// A notification chime is playing: toasts coming in together ring once.
static RINGING: AtomicBool = AtomicBool::new(false);

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed) && std::env::var("RESC_SOUNDS").map_or(true, |v| v != "0")
}

/// Plays it in the background (when sounds are on).
pub fn play(s: Sound) {
    if !enabled() {
        return;
    }
    if s == Sound::Notify && RINGING.swap(true, Ordering::Relaxed) {
        return;
    }
    let _ = std::thread::Builder::new().name("resc-sound".into()).spawn(move || {
        if let Err(e) = play_now(s) {
            if std::env::var_os("RESC_DEBUG").is_some() {
                eprintln!("sound {:?}: {e}", s);
            }
        }
        if s == Sound::Notify {
            RINGING.store(false, Ordering::Relaxed);
        }
    });
}

/// Plays it here and returns when it has been played.
pub fn play_now(s: Sound) -> std::io::Result<()> {
    let mut p = crate::pulse::Pulse::connect("resc-desk")?;
    p.play(s.name(), &render(s), RATE)
}

pub fn render(s: Sound) -> Vec<i16> {
    let mut m = match s {
        Sound::Notify => notify(),
    };
    m.reverb(0.18);
    m.finish(0.42)
}

/// A RIFF WAVE file of it.
pub fn wav(s: Sound) -> Vec<u8> {
    let pcm = render(s);
    let data = pcm.len() as u32 * 2;
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend(b"RIFF");
    w.extend((36 + data).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes()); // PCM
    w.extend(2u16.to_le_bytes());
    w.extend(RATE.to_le_bytes());
    w.extend((RATE * 4).to_le_bytes());
    w.extend(4u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend(data.to_le_bytes());
    for v in pcm {
        w.extend(v.to_le_bytes());
    }
    w
}

// ------------------------------------------------------------------ mixing

struct Mix {
    l: Vec<f32>,
    r: Vec<f32>,
}

/// Equal-power gains for a pan in -1..1.
fn pan(p: f32) -> (f32, f32) {
    let a = (p.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (a.cos(), a.sin())
}

impl Mix {
    fn new(secs: f32) -> Mix {
        let n = (secs * SR) as usize;
        Mix { l: vec![0.0; n], r: vec![0.0; n] }
    }

    fn add(&mut self, i: usize, l: f32, r: f32) {
        if i < self.l.len() {
            self.l[i] += l;
            self.r[i] += r;
        }
    }

    /// A bell: `partials` of (ratio, level, decay s) over `f`, from `at` (s), panned.
    fn bell(&mut self, at: f32, f: f32, amp: f32, p: f32, attack: f32, partials: &[(f32, f32, f32)]) {
        let (gl, gr) = pan(p);
        let start = (at * SR) as usize;
        let long = partials.iter().map(|q| q.2).fold(0.0, f32::max);
        let n = ((long * 7.0 + attack) * SR) as usize;
        for k in 0..n {
            let t = k as f32 / SR;
            let att = if t < attack { (t / attack * std::f32::consts::FRAC_PI_2).sin() } else { 1.0 };
            let mut v = 0.0;
            for &(ratio, lvl, tau) in partials {
                v += lvl * (TAU * f * ratio * t).sin() * (-t / tau).exp();
            }
            let v = v * amp * att;
            self.add(start + k, v * gl, v * gr);
        }
    }

    /// A Schroeder reverb (four combs and two all-passes per side, the sides' lengths apart),
    /// `wet` of it over the dry sound.
    fn reverb(&mut self, wet: f32) {
        fn side(x: &[f32], spread: usize) -> Vec<f32> {
            let combs = [1557, 1617, 1491, 1422].map(|d| d + spread);
            let mut out = vec![0.0f32; x.len()];
            for d in combs {
                let mut buf = vec![0.0f32; d];
                let mut lp = 0.0;
                for (i, o) in out.iter_mut().enumerate() {
                    let y = buf[i % d];
                    lp = y * 0.6 + lp * 0.4; // damping: highs die first
                    buf[i % d] = x[i] + lp * 0.80;
                    *o += y * 0.25;
                }
            }
            for d in [556 + spread, 225 + spread / 2] {
                let mut buf = vec![0.0f32; d];
                for i in 0..out.len() {
                    let b = buf[i % d];
                    let y = -out[i] + b;
                    buf[i % d] = out[i] + b * 0.5;
                    out[i] = y;
                }
            }
            out
        }
        let (wl, wr) = (side(&self.l, 0), side(&self.r, 23));
        for i in 0..self.l.len() {
            self.l[i] = self.l[i] * (1.0 - wet * 0.5) + wl[i] * wet;
            self.r[i] = self.r[i] * (1.0 - wet * 0.5) + wr[i] * wet;
        }
    }

    /// Soft-clipped, the peak at `peak`, the last 0.25 s faded: 16-bit interleaved.
    fn finish(mut self, peak: f32) -> Vec<i16> {
        let n = self.l.len();
        let fade = (0.25 * SR) as usize;
        for i in n.saturating_sub(fade)..n {
            let g = (n - i) as f32 / fade as f32;
            self.l[i] *= g * g;
            self.r[i] *= g * g;
        }
        // DC out (the thump's tail), one pole at ~10 Hz.
        for ch in [&mut self.l, &mut self.r] {
            let (mut x1, mut y1) = (0.0f32, 0.0f32);
            for v in ch.iter_mut() {
                let y = *v - x1 + 0.9987 * y1;
                x1 = *v;
                y1 = y;
                *v = y;
            }
        }
        let max = self.l.iter().chain(&self.r).fold(1e-6f32, |m, v| m.max(v.abs()));
        let mut out = Vec::with_capacity(n * 2);
        for i in 0..n {
            for v in [self.l[i], self.r[i]] {
                let s = (v / max * 1.2).tanh() / 1.2f32.tanh() * peak;
                out.push((s * 32767.0) as i16);
            }
        }
        out
    }
}

fn hz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

// ------------------------------------------------------------------ the sounds

/// Two short rising glass notes, B5 then E6.
fn notify() -> Mix {
    let mut m = Mix::new(1.1);
    let parts = [(1.0, 1.0, 0.26), (2.0, 0.2, 0.11), (2.76, 0.12, 0.05), (0.5, 0.18, 0.14)];
    m.bell(0.0, hz(83.0), 0.8, -0.15, 0.003, &parts);
    m.bell(0.085, hz(88.0), 1.0, 0.15, 0.003, &parts);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendered() {
        for s in [Sound::Notify] {
            let pcm = render(s);
            assert_eq!(pcm.len() % 2, 0);
            let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!(peak > 8000 && peak < 32767, "{s:?} peak {peak}");
            assert_eq!(wav(s).len(), 44 + pcm.len() * 2);
        }
    }
}
