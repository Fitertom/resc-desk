//! The system's sounds, synthesized here (no sound files): the start-up sound, timed to the
//! boot animation's burst (boot.rs), and the notification chime for programs' toasts
//! (toast.rs). 16-bit stereo at `RATE`, played through our PulseAudio client on a thread of
//! its own, so the event loop never waits for the sound server.
//!
//! Start-up, from the burst (t = 0): a low thump and a wide airy whoosh as the ball bursts;
//! a D major add9 chord blooming out with it; a shower of glassy pings, one per handful of
//! particles, thinning out as the trails fade (`TRAIL_FOR`, 2.5 s); and as the desktop shows
//! (`SHOW_AT`, 2.6 s) two bell notes that close it. Notification: two short rising glass
//! notes, quieter than the start-up sound. A small reverb under both.
//!
//! `resc-desk sound play boot|notify` plays one, `resc-desk sound wav boot|notify FILE`
//! writes it out; `RESC_SOUNDS=0` or «Параметры» → «Звук» → «Звуки системы» turns them off.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};

pub const RATE: u32 = 48000;
const SR: f32 = RATE as f32;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sound {
    Boot,
    Notify,
}

impl Sound {
    pub fn parse(s: &str) -> Option<Sound> {
        match s {
            "boot" | "startup" => Some(Sound::Boot),
            "notify" | "notification" => Some(Sound::Notify),
            _ => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Sound::Boot => "desktop-login",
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

/// The start-up sound, rendered ahead (it takes a quarter of a second) so the burst is heard
/// when it is seen.
static BOOT_PCM: std::sync::OnceLock<Vec<i16>> = std::sync::OnceLock::new();

/// Renders the start-up sound in the background (the boot animation's ball is up).
pub fn prepare() {
    if enabled() && BOOT_PCM.get().is_none() {
        let _ = std::thread::Builder::new().name("resc-sound".into()).spawn(|| {
            BOOT_PCM.get_or_init(|| render(Sound::Boot));
        });
    }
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
    match s {
        Sound::Boot => p.play(s.name(), BOOT_PCM.get_or_init(|| render(s)), RATE),
        _ => p.play(s.name(), &render(s), RATE),
    }
}

pub fn render(s: Sound) -> Vec<i16> {
    let mut m = match s {
        Sound::Boot => boot(),
        Sound::Notify => notify(),
    };
    m.reverb(if s == Sound::Boot { 0.28 } else { 0.18 });
    m.finish(if s == Sound::Boot { 0.70 } else { 0.42 })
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

struct Rng(u64);

impl Rng {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as f32) / (1u64 << 24) as f32
    }
}

fn hz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

/// A glass bell's partials: the fundamental, a bright inharmonic pair dying fast.
const GLASS: [(f32, f32, f32); 4] = [(1.0, 1.0, 0.9), (2.0, 0.22, 0.35), (2.76, 0.14, 0.18), (5.4, 0.05, 0.07)];

// ------------------------------------------------------------------ the sounds

/// From the burst; the boot animation's times (boot.rs): trails gone by 2.5 s, desktop from
/// 2.6 s.
fn boot() -> Mix {
    let mut m = Mix::new(5.2);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let n = m.l.len();

    // The burst: a thump falling from 110 to 42 Hz.
    let mut ph = 0.0f32;
    for k in 0..(1.2 * SR) as usize {
        let t = k as f32 / SR;
        let f = 42.0 + 68.0 * (-t / 0.06).exp();
        ph += TAU * f / SR;
        let env = (1.0 - (-t / 0.004).exp()) * (-t / 0.32).exp();
        let v = ph.sin() * env * 0.55;
        m.add(k, v, v);
    }

    // The whoosh: noise, its low-pass falling from ~7 kHz to ~300 Hz, each side its own.
    let (mut sl, mut sr) = (0.0f32, 0.0f32);
    for k in 0..(2.2 * SR) as usize {
        let t = k as f32 / SR;
        let fc = 300.0 + 6700.0 * (-t / 0.35).exp();
        let a = 1.0 - (-TAU * fc / SR).exp();
        sl += a * (rng.f() * 2.0 - 1.0 - sl);
        sr += a * (rng.f() * 2.0 - 1.0 - sr);
        let env = (1.0 - (-t / 0.012).exp()) * (-t / 0.45).exp() * 0.42;
        m.add(k, sl * env, sr * env);
    }

    // The bloom: D major add9, each note two voices a few cents apart, one per side, rising a
    // touch into tune as the ball spreads.
    let chord = [(50.0, 0.9), (57.0, 0.8), (62.0, 0.7), (66.0, 0.55), (69.0, 0.5), (76.0, 0.32)];
    for (i, &(note, lvl)) in chord.iter().enumerate() {
        let f = hz(note);
        let p = (i as f32 / (chord.len() - 1) as f32 - 0.5) * 0.7;
        let (gl, gr) = pan(p);
        let (mut a, mut b) = (rng.f() * TAU, rng.f() * TAU);
        for k in 0..n {
            let t = k as f32 / SR;
            let glide = 1.0 - 0.012 * (-t / 0.25).exp();
            a += TAU * f * glide * 1.0012 / SR;
            b += TAU * f * glide * 0.9988 / SR;
            let att = 1.0 - (-t / 0.09).exp();
            let env = att * ((-t / 1.5).exp() * 0.8 + (-t / 3.5).exp() * 0.2);
            let va = (a.sin() + 0.12 * (2.0 * a).sin()) * env * lvl * 0.075;
            let vb = (b.sin() + 0.12 * (2.0 * b).sin()) * env * lvl * 0.075;
            m.add(k, va * gl + vb * 0.35 * gl, vb * gr + va * 0.35 * gr);
        }
    }

    // The particles: pings in D major pentatonic, two to four octaves up, all over the
    // stereo field, most of them early, thinning out until the trails are gone.
    let scale = [62.0, 64.0, 66.0, 69.0, 71.0];
    for _ in 0..170 {
        let t = (-(1.0 - rng.f()).ln() * 0.55).min(2.45);
        let note = scale[(rng.f() * 5.0) as usize % 5] + 12.0 * (1 + (rng.f() * 2.6) as i32) as f32;
        let amp = 0.035 * (1.0 - t / 2.6).powf(1.3) * (0.4 + 0.6 * rng.f());
        let tau = 0.06 + 0.16 * rng.f();
        let parts = [(1.0, 1.0, tau), (2.76, 0.25, tau * 0.4)];
        m.bell(t, hz(note), amp, rng.f() * 2.0 - 1.0, 0.002, &parts);
    }

    // The desktop shows: two bell notes, A5 then D6, closing it.
    m.bell(2.6, hz(81.0), 0.14, -0.2, 0.004, &GLASS);
    m.bell(2.69, hz(86.0), 0.16, 0.2, 0.004, &GLASS);
    m.bell(2.6, hz(62.0), 0.07, 0.0, 0.03, &[(1.0, 1.0, 1.1), (2.0, 0.2, 0.5)]);
    m
}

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
        for s in [Sound::Boot, Sound::Notify] {
            let pcm = render(s);
            assert_eq!(pcm.len() % 2, 0);
            let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!(peak > 8000 && peak < 32767, "{s:?} peak {peak}");
            assert_eq!(wav(s).len(), 44 + pcm.len() * 2);
        }
    }
}
