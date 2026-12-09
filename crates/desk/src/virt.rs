//! Virtual monitors for other programs: a program connects to `resc-desk-<display>.virt`
//! in the runtime directory and a monitor of the size it asks for appears on the desk
//! (to the right of the others unless it was placed before); when it disconnects, the
//! monitor goes. The program gets the frames through shared memory and shows them where it
//! likes: an AIO cooler's screen (hongtai-panel `desk` mode), a phone, a capture card.
//!
//! The protocol, one connection per monitor:
//! - program → desk: `resc-virt 1 NAME W H HZ [SCALE]\n`
//!   (NAME: letters, digits, `-` and `_`; W×H pixels; HZ frames a second at most;
//!   SCALE: the UI scale of the monitor, 1 by default)
//! - desk → program: `ok W H STRIDE\n` with a memfd (SCM_RIGHTS) holding one XRGB8888
//!   frame (little endian, so the bytes are B, G, R, X), or `err REASON\n` and close.
//! - desk → program: `F` each time a new frame is in the memfd. The desk does not touch
//!   the memfd again until the program answers `A` (it has read the frame), so a slow
//!   program only gets fewer frames, always the newest.
//!
//! Wraps whatever backend runs the real monitors: everything that is not a virtual
//! monitor goes to it untouched.
use crate::backend::{take_damage, Backend, OutSpec};
use crate::desk::{Desk, TOK_KIND_MASK};
use crate::render::{render_output, Canvas};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};

pub const TOK_VIRT: u64 = 7 << 56;
const SUB_LISTENER: u64 = 0;
// Per slot: the socket at 2n+1, the pacing timer at 2n+2.

struct Mon {
    slot: u64,
    out_id: u32,
    sock: UnixStream,
    timer: sys::TimerFd,
    map: sys::Mmap,
    _memfd: OwnedFd,
    fb: Vec<u32>,
    w: i32,
    h: i32,
    /// The program has read the last frame: the memfd is ours to fill.
    ready: bool,
    /// `fb` holds a frame the program has not had yet.
    fresh: bool,
}

/// Connected, the hello line not read whole yet.
struct Hello {
    slot: u64,
    sock: UnixStream,
    buf: Vec<u8>,
}

pub struct Virt {
    inner: Box<dyn Backend>,
    listener: Option<UnixListener>,
    path: String,
    mons: Vec<Mon>,
    hellos: Vec<Hello>,
    next_slot: u64,
}

impl Virt {
    pub fn wrap(inner: Box<dyn Backend>, d: &mut Desk, path: String) -> Virt {
        let _ = std::fs::remove_file(&path);
        let listener = match UnixListener::bind(&path) {
            Ok(l) => {
                let _ = l.set_nonblocking(true);
                let _ = d.ep.add(l.as_raw_fd(), TOK_VIRT | SUB_LISTENER, sys::EPOLLIN);
                Some(l)
            }
            Err(e) => {
                eprintln!("virt: no socket at {path} ({e}): virtual monitors are off");
                None
            }
        };
        Virt { inner, listener, path, mons: Vec::new(), hellos: Vec::new(), next_slot: 0 }
    }

    fn mon_of(&self, d: &Desk, oi: usize) -> Option<usize> {
        let id = d.outputs.get(oi)?.id;
        self.mons.iter().position(|m| m.out_id == id)
    }

    fn accept(&mut self, d: &mut Desk) {
        let Some(l) = &self.listener else { return };
        while let Ok((sock, _)) = l.accept() {
            let _ = sock.set_nonblocking(true);
            let slot = self.next_slot;
            self.next_slot += 1;
            if d.ep.add(sock.as_raw_fd(), TOK_VIRT | (2 * slot + 1), sys::EPOLLIN).is_ok() {
                self.hellos.push(Hello { slot, sock, buf: Vec::new() });
            }
        }
    }

    fn hello_readable(&mut self, d: &mut Desk, hi: usize) {
        let mut chunk = [0u8; 256];
        let line = loop {
            let h = &mut self.hellos[hi];
            match h.sock.read(&mut chunk) {
                Ok(0) => return self.drop_hello(d, hi),
                Ok(n) => {
                    h.buf.extend_from_slice(&chunk[..n]);
                    if let Some(p) = h.buf.iter().position(|&b| b == b'\n') {
                        break String::from_utf8_lossy(&h.buf[..p]).into_owned();
                    }
                    if h.buf.len() > 512 {
                        return self.refuse(d, hi, "hello too long");
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                Err(_) => return self.drop_hello(d, hi),
            }
        };
        let Some(req) = parse_hello(&line) else { return self.refuse(d, hi, "bad hello: resc-virt 1 NAME W H HZ [SCALE]") };
        if d.outputs.iter().any(|o| o.name == req.name) {
            return self.refuse(d, hi, "a monitor with that name is already on");
        }
        let stride = req.w as usize * 4;
        let size = stride * req.h as usize;
        let (memfd, map, timer) = match make_shared(size) {
            Ok(x) => x,
            Err(e) => return self.refuse(d, hi, &format!("no shared memory: {e}")),
        };
        let h = self.hellos.remove(hi);
        let _ = sys::send_with_fds(h.sock.as_fd(), format!("ok {} {} {stride}\n", req.w, req.h).as_bytes(), &[memfd.as_raw_fd()]);
        let _ = d.ep.add(timer.fd.as_raw_fd(), TOK_VIRT | (2 * h.slot + 2), sys::EPOLLIN);
        // Sized so the monitor's UI scale is what was asked: its plane in the main monitor's
        // millimetres (relayout turns millimetres into pixels with mm_k).
        let k = if d.mm_k > 0.0 { d.mm_k } else { 96.0 / 25.4 };
        let mm = (req.w as f64 / (k * req.scale), req.h as f64 / (k * req.scale));
        let spec = OutSpec { w: req.w, h: req.h, scale: req.scale, mm: Some(mm), pos_mm: None, hz: Some(req.hz as f64) };
        let oi = d.add_output(req.name.clone(), req.w, req.h, &spec, req.hz * 1000);
        let out_id = d.outputs[oi].id;
        eprintln!("virt: {} {}x{} @ {} Hz connected", req.name, req.w, req.h, req.hz);
        self.mons.push(Mon { slot: h.slot, out_id, sock: h.sock, timer, map, _memfd: memfd, fb: Vec::new(), w: req.w, h: req.h, ready: true, fresh: false });
        crate::wm::outputs_changed(d);
        d.damage_all();
    }

    fn refuse(&mut self, d: &mut Desk, hi: usize, why: &str) {
        eprintln!("virt: refused: {why}");
        let _ = self.hellos[hi].sock.write_all(format!("err {why}\n").as_bytes());
        self.drop_hello(d, hi);
    }

    fn drop_hello(&mut self, d: &mut Desk, hi: usize) {
        let h = self.hellos.remove(hi);
        d.ep.remove(h.sock.as_raw_fd());
    }

    fn mon_readable(&mut self, d: &mut Desk, mi: usize) {
        let mut buf = [0u8; 64];
        loop {
            match self.mons[mi].sock.read(&mut buf) {
                Ok(0) => return self.disconnect(d, mi),
                Ok(n) => {
                    if buf[..n].contains(&b'A') {
                        self.mons[mi].ready = true;
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return self.disconnect(d, mi),
            }
        }
        if self.send(mi).is_err() {
            self.disconnect(d, mi);
        }
    }

    /// The newest frame into the memfd, if the program is ready for one.
    fn send(&mut self, mi: usize) -> std::io::Result<()> {
        let m = &mut self.mons[mi];
        if !m.ready || !m.fresh || m.fb.len() != (m.w * m.h) as usize {
            return Ok(());
        }
        let bytes = unsafe { std::slice::from_raw_parts(m.fb.as_ptr() as *const u8, m.fb.len() * 4) };
        m.map.as_mut_slice()[..bytes.len()].copy_from_slice(bytes);
        m.ready = false;
        m.fresh = false;
        match m.sock.write(b"F") {
            Ok(_) => Ok(()),
            // Cannot happen with one byte a frame and an answer before the next: treat as gone.
            Err(e) => Err(e),
        }
    }

    fn disconnect(&mut self, d: &mut Desk, mi: usize) {
        let m = self.mons.remove(mi);
        d.ep.remove(m.sock.as_raw_fd());
        d.ep.remove(m.timer.fd.as_raw_fd());
        if let Some(oi) = d.output_index(m.out_id) {
            let name = d.outputs[oi].name.clone();
            eprintln!("virt: {name} disconnected");
            if d.outputs.len() > 1 {
                d.remove_output(oi);
                d.damage_all();
            }
        }
    }
}

struct Req {
    name: String,
    w: i32,
    h: i32,
    hz: i32,
    scale: f64,
}

fn parse_hello(line: &str) -> Option<Req> {
    let mut it = line.split_whitespace();
    if it.next()? != "resc-virt" || it.next()? != "1" {
        return None;
    }
    let name = it.next()?.to_string();
    if name.is_empty() || name.len() > 32 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    let w: i32 = it.next()?.parse().ok()?;
    let h: i32 = it.next()?.parse().ok()?;
    let hz: i32 = it.next()?.parse().ok()?;
    let scale: f64 = match it.next() {
        Some(s) => s.parse().ok()?,
        None => 1.0,
    };
    let ok = (64..=8192).contains(&w) && (64..=8192).contains(&h) && (1..=1000).contains(&hz) && (0.5..=4.0).contains(&scale);
    ok.then_some(Req { name, w, h, hz, scale })
}

fn make_shared(size: usize) -> std::io::Result<(OwnedFd, sys::Mmap, sys::TimerFd)> {
    let memfd = sys::memfd("resc-virt", size)?;
    let map = sys::Mmap::map(memfd.as_fd(), size, true, true)?;
    let timer = sys::TimerFd::new()?;
    Ok((memfd, map, timer))
}

impl Backend for Virt {
    fn dispatch(&mut self, d: &mut Desk, token: u64) {
        if token & TOK_KIND_MASK != TOK_VIRT {
            return self.inner.dispatch(d, token);
        }
        let sub = token & !TOK_KIND_MASK;
        if sub == SUB_LISTENER {
            return self.accept(d);
        }
        let slot = (sub - 1) / 2;
        if sub % 2 == 1 {
            if let Some(hi) = self.hellos.iter().position(|h| h.slot == slot) {
                return self.hello_readable(d, hi);
            }
            if let Some(mi) = self.mons.iter().position(|m| m.slot == slot) {
                self.mon_readable(d, mi);
            }
        } else if let Some(mi) = self.mons.iter().position(|m| m.slot == slot) {
            if self.mons[mi].timer.read() > 0 {
                if let Some(oi) = d.output_index(self.mons[mi].out_id) {
                    d.outputs[oi].frame_pending = false;
                }
            }
        }
    }

    fn present(&mut self, d: &mut Desk, oi: usize) {
        let Some(mi) = self.mon_of(d, oi) else { return self.inner.present(d, oi) };
        let (pw, ph) = (d.outputs[oi].pw, d.outputs[oi].ph);
        let m = &mut self.mons[mi];
        if m.fb.len() != (pw * ph) as usize {
            m.fb = vec![0xff00_0000; (pw * ph) as usize];
            let r = d.outputs[oi].rect();
            d.outputs[oi].damage.add(r);
        }
        let dmg = take_damage(d, oi);
        let t0 = sys::now_ns();
        let painted = {
            let m = &mut self.mons[mi];
            let mut cv = Canvas { px: &mut m.fb, w: pw, h: ph, stride: pw as usize };
            render_output(d, oi, &mut cv, &dmg)
        };
        let o = &mut d.outputs[oi];
        o.frames += 1;
        o.frame_pending = true;
        // Paced like a monitor at its refresh: the next frame a period after this one began.
        let period = 1_000_000_000_000u64 / o.refresh_mhz.max(1000) as u64;
        let m = &mut self.mons[mi];
        m.timer.arm(period.saturating_sub(sys::now_ns() - t0).max(1000), 0);
        if !painted.is_empty() {
            m.fresh = true;
        }
        if self.send(mi).is_err() {
            self.disconnect(d, mi);
        }
    }

    fn read_pixels(&mut self, d: &mut Desk, oi: usize) -> Option<(Vec<u32>, i32, i32)> {
        match self.mon_of(d, oi) {
            Some(mi) => {
                let m = &self.mons[mi];
                (m.fb.len() == (m.w * m.h) as usize).then(|| (m.fb.clone(), m.w, m.h))
            }
            None => self.inner.read_pixels(d, oi),
        }
    }

    fn flush(&mut self) {
        self.inner.flush()
    }

    fn cursor(&mut self, d: &mut Desk, oi: usize) {
        // The pointer is drawn into a virtual monitor's frames (no cursor plane).
        if self.mon_of(d, oi).is_none() {
            self.inner.cursor(d, oi)
        }
    }

    fn housekeeping(&mut self, d: &mut Desk) {
        self.inner.housekeeping(d)
    }

    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn monitors(&self, d: &Desk) -> Vec<crate::monitors::MonInfo> {
        self.inner.monitors(d)
    }

    fn reconfigure(&mut self, d: &mut Desk) {
        self.inner.reconfigure(d)
    }
}

impl Drop for Virt {
    fn drop(&mut self) {
        if self.listener.is_some() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_hello;

    #[test]
    fn hello_lines() {
        let r = parse_hello("resc-virt 1 LCD 960 480 60").unwrap();
        assert_eq!((r.name.as_str(), r.w, r.h, r.hz, r.scale), ("LCD", 960, 480, 60, 1.0));
        assert_eq!(parse_hello("resc-virt 1 LCD 960 480 60 1.5").unwrap().scale, 1.5);
        assert!(parse_hello("resc-virt 2 LCD 960 480 60").is_none());
        assert!(parse_hello("resc-virt 1 L/CD 960 480 60").is_none());
        assert!(parse_hello("resc-virt 1 LCD 10 480 60").is_none());
        assert!(parse_hello("resc-virt 1 LCD 960 480").is_none());
    }
}
