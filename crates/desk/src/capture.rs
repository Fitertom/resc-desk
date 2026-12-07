//! ext-image-copy-capture (with ext-image-capture-source and ext-foreign-toplevel-list): what
//! xdg-desktop-portal-wlr (0.8+) streams through PipeWire when a program shares the screen —
//! a monitor, one window, or every monitor at once.
//!
//! - A monitor: its frames as screencopy.rs reads them.
//! - A window: its frame cut out of the monitor it is on (what shows there: a window over it
//!   shows too), following it as it moves; its size changing starts the stream over at the
//!   new size (the portal is told by new constraints).
//! - «Все мониторы»: a window of the list that is no window, every monitor side by side as
//!   they are laid out, at most 3840 px wide.
//!
//! A frame is answered once something new was drawn where it looks (the first one at once),
//! so a still screen costs nothing. While a monitor is read no game goes straight to it
//! (screencopy::captured: frames of ours, or the stream would see nothing new).
//! Buffers: shared memory, XRGB8888. The pointer is in the picture as shown.
use crate::backend::Backend;
use crate::desk::Desk;
use crate::geom::Rect;
use crate::shm::{Buffer, FMT_ARGB8888, FMT_XRGB8888};
use crate::state::*;
use std::rc::Rc;
use wl::protocol::*;
use wl::{Iface, ObjId};

/// What a capture source stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// An output, by id.
    Output(u32),
    Window(WKey),
    /// Every monitor, side by side.
    All,
}

pub struct Session {
    pub source: Source,
    /// The size told to the client (physical px).
    pub w: i32,
    pub h: i32,
    /// Ended (the source gone): frames fail.
    pub stopped: bool,
    /// What was last sent: the frame counts of the outputs it reads then.
    pub last: u64,
}

pub struct Frame {
    pub session: ObjId,
    pub buffer: Option<ObjId>,
    pub captured: bool,
}

/// A capture asked for, waiting for something new.
pub struct Pending {
    client: CKey,
    frame: ObjId,
    session: ObjId,
    buffer: Rc<Buffer>,
}

/// A toplevel handle sent to a list: the window (None: «Все мониторы») and what was told.
pub struct Handle {
    pub client: CKey,
    pub obj: ObjId,
    pub win: Option<WKey>,
    pub title: String,
    pub app_id: String,
    pub closed: bool,
}

#[derive(Default)]
pub struct State {
    pub pending: Vec<Pending>,
    /// Toplevel list objects (client, object), until stopped.
    pub lists: Vec<(CKey, ObjId)>,
    pub handles: Vec<Handle>,
}

/// The identifier the portal shows a window by (also what the share picker answers).
pub fn identifier(win: Option<WKey>) -> String {
    match win {
        Some(k) => format!("resc-{}-{}", k.idx, k.gen),
        None => "resc-all".into(),
    }
}

pub const ALL_TITLE: &str = "Все мониторы";

/// The windows a list shows: those on screen as programs (no desktop, no toasts), and the
/// pseudo window for every monitor; (window, title, app id).
fn listed(d: &Desk) -> Vec<(Option<WKey>, String, String)> {
    let mut v: Vec<(Option<WKey>, String, String)> = d
        .windows
        .iter()
        .filter(|(_, w)| !w.desktop() && !w.toast && d.surfaces.get(w.surf).is_some_and(|s| s.mapped))
        .map(|(k, w)| (Some(k), w.title.clone(), w.app_id.clone()))
        .collect();
    if d.outputs.len() > 1 {
        v.push((None, ALL_TITLE.into(), "resc.all".into()));
    }
    v
}

fn send_handle(c: &mut Client, list: ObjId, win: Option<WKey>, title: &str, app_id: &str) -> ObjId {
    let ver = c.version(list);
    let h = c.insert_server(Iface::ExtForeignToplevelHandleV1, ver, Data::ToplevelHandle(win.map_or(TopRef::All, TopRef::Window)));
    ext_foreign_toplevel_list_v1::evt::toplevel(&mut c.conn, list, h);
    ext_foreign_toplevel_handle_v1::evt::identifier(&mut c.conn, h, &identifier(win));
    ext_foreign_toplevel_handle_v1::evt::title(&mut c.conn, h, title);
    ext_foreign_toplevel_handle_v1::evt::app_id(&mut c.conn, h, app_id);
    ext_foreign_toplevel_handle_v1::evt::done(&mut c.conn, h);
    h
}

/// A toplevel list bound: every window now, and later ones as they come (`sync`).
pub fn list_bound(d: &mut Desk, ck: CKey, list: ObjId) {
    d.capture.lists.push((ck, list));
    let now = listed(d);
    let Some(c) = d.clients.get_mut(ck) else { return };
    for (win, title, app_id) in now {
        let obj = send_handle(c, list, win, &title, &app_id);
        d.capture.handles.push(Handle { client: ck, obj, win, title, app_id, closed: false });
    }
}

/// `stop` on a list: no more toplevels; finished.
pub fn list_stop(d: &mut Desk, ck: CKey, list: ObjId) {
    let had = d.capture.lists.len();
    d.capture.lists.retain(|l| *l != (ck, list));
    if d.capture.lists.len() != had {
        if let Some(c) = d.clients.get_mut(ck) {
            ext_foreign_toplevel_list_v1::evt::finished(&mut c.conn, list);
        }
    }
}

pub fn list_gone(d: &mut Desk, ck: CKey, list: ObjId) {
    d.capture.lists.retain(|l| *l != (ck, list));
}

pub fn handle_gone(d: &mut Desk, ck: CKey, h: ObjId) {
    d.capture.handles.retain(|x| !(x.client == ck && x.obj == h));
}

/// Each pass of the main loop: windows come, go and change title in the lists; sessions on
/// a window gone stop.
pub fn sync(d: &mut Desk) {
    d.capture.handles.retain(|h| d.clients.get(h.client).is_some_and(|c| c.dead.is_none()));
    d.capture.lists.retain(|(ck, _)| d.clients.get(*ck).is_some_and(|c| c.dead.is_none()));
    if !d.capture.lists.is_empty() || !d.capture.handles.is_empty() {
        let now = listed(d);
        // Gone or changed.
        for i in 0..d.capture.handles.len() {
            let h = &d.capture.handles[i];
            if h.closed {
                continue;
            }
            let cur = now.iter().find(|(w, _, _)| *w == h.win);
            let (ck, obj) = (h.client, h.obj);
            let Some(c) = d.clients.get_mut(ck) else { continue };
            match cur {
                None => {
                    ext_foreign_toplevel_handle_v1::evt::closed(&mut c.conn, obj);
                    d.capture.handles[i].closed = true;
                }
                Some((_, title, app_id)) => {
                    let h = &mut d.capture.handles[i];
                    let mut changed = false;
                    if *title != h.title {
                        ext_foreign_toplevel_handle_v1::evt::title(&mut c.conn, obj, title);
                        h.title = title.clone();
                        changed = true;
                    }
                    if *app_id != h.app_id {
                        ext_foreign_toplevel_handle_v1::evt::app_id(&mut c.conn, obj, app_id);
                        h.app_id = app_id.clone();
                        changed = true;
                    }
                    if changed {
                        ext_foreign_toplevel_handle_v1::evt::done(&mut c.conn, obj);
                    }
                }
            }
        }
        // New, to every list.
        for (ck, list) in d.capture.lists.clone() {
            for (win, title, app_id) in &now {
                if d.capture.handles.iter().any(|h| h.client == ck && h.win == *win && !h.closed) {
                    continue;
                }
                let Some(c) = d.clients.get_mut(ck) else { continue };
                let obj = send_handle(c, list, *win, title, app_id);
                d.capture.handles.push(Handle { client: ck, obj, win: *win, title: title.clone(), app_id: app_id.clone(), closed: false });
            }
        }
    }
}

// ------------------------------------------------------------------ sources and sessions

/// The output a window is read from: the one under its middle.
fn window_output(d: &Desk, wk: WKey) -> Option<(usize, Rect)> {
    let f = crate::wm::frame_rect(d, wk)?;
    let (cx, cy) = (f.x as f64 + f.w as f64 / 2.0, f.y as f64 + f.h as f64 / 2.0);
    let oi = d.output_at(cx, cy).or_else(|| (0..d.outputs.len()).find(|&i| d.outputs[i].rect().overlaps(&f)))?;
    let r = f.intersect(&d.outputs[oi].rect());
    (!r.is_empty()).then_some((oi, r))
}

/// The desktop's bounds (logical) and the scale the whole is read at.
fn all_layout(d: &Desk) -> Option<(Rect, f64)> {
    let b = d.outputs.iter().map(|o| o.rect()).reduce(|a, b| a.union(&b))?;
    let k = (3840.0 / b.w.max(1) as f64).min(1.0);
    Some((b, k))
}

/// Where a source is read from now: (output index, rect in its physical px) for a monitor or
/// a window; None for every monitor (and a source gone).
fn region(d: &Desk, s: Source) -> Option<(usize, Rect)> {
    match s {
        Source::Output(id) => {
            let oi = d.output_index(id)?;
            let o = &d.outputs[oi];
            Some((oi, Rect::new(0, 0, o.pw, o.ph)))
        }
        Source::Window(wk) => {
            let (oi, r) = window_output(d, wk)?;
            let o = &d.outputs[oi];
            let (s, or) = (o.scale, o.rect());
            let x0 = ((r.x - or.x) as f64 * s).floor() as i32;
            let y0 = ((r.y - or.y) as f64 * s).floor() as i32;
            let x1 = ((r.x1() - or.x) as f64 * s).ceil() as i32;
            let y1 = ((r.y1() - or.y) as f64 * s).ceil() as i32;
            let pr = Rect::from_edges(x0, y0, x1, y1).intersect(&Rect::new(0, 0, o.pw, o.ph));
            (!pr.is_empty()).then_some((oi, pr))
        }
        Source::All => None,
    }
}

/// The picture's size for a source now (physical px); None: the source is gone.
fn size(d: &Desk, s: Source) -> Option<(i32, i32)> {
    match s {
        Source::All => {
            let (b, k) = all_layout(d)?;
            Some((((b.w as f64) * k).round().max(1.0) as i32, ((b.h as f64) * k).round().max(1.0) as i32))
        }
        _ => region(d, s).map(|(_, r)| (r.w, r.h)),
    }
}

/// The outputs a source reads, and a count that grows with every frame any of them draws.
fn counter(d: &Desk, s: Source) -> (Vec<usize>, u64) {
    let outs: Vec<usize> = match s {
        Source::All => (0..d.outputs.len()).collect(),
        _ => region(d, s).map(|(oi, _)| vec![oi]).unwrap_or_default(),
    };
    let n = outs.iter().map(|&i| d.outputs[i].frames).sum();
    (outs, n)
}

pub fn source_for_output(d: &Desk, ck: CKey, output: ObjId) -> Data {
    match d.clients.get(ck).and_then(|c| c.obj(output)).map(|o| &o.data) {
        Some(Data::Output(o)) => Data::CaptureSource(Some(Source::Output(*o))),
        _ => Data::CaptureSource(None),
    }
}

pub fn source_for_toplevel(d: &Desk, ck: CKey, handle: ObjId) -> Data {
    match d.clients.get(ck).and_then(|c| c.obj(handle)).map(|o| &o.data) {
        Some(Data::ToplevelHandle(TopRef::Window(wk))) => Data::CaptureSource(Some(Source::Window(*wk))),
        Some(Data::ToplevelHandle(TopRef::All)) => Data::CaptureSource(Some(Source::All)),
        _ => Data::CaptureSource(None),
    }
}

fn send_constraints(c: &mut Client, session: ObjId, w: i32, h: i32) {
    ext_image_copy_capture_session_v1::evt::buffer_size(&mut c.conn, session, w as u32, h as u32);
    ext_image_copy_capture_session_v1::evt::shm_format(&mut c.conn, session, FMT_XRGB8888);
    ext_image_copy_capture_session_v1::evt::done(&mut c.conn, session);
}

/// create_session: its constraints at once (or stopped: the source is gone).
pub fn create_session(d: &mut Desk, ck: CKey, session: ObjId, ver: u32, source: ObjId) {
    let src = match d.clients.get(ck).and_then(|c| c.obj(source)).map(|o| &o.data) {
        Some(Data::CaptureSource(s)) => *s,
        _ => None,
    };
    let sz = src.and_then(|s| size(d, s));
    let (w, h) = sz.unwrap_or((1, 1));
    let s = Session { source: src.unwrap_or(Source::All), w, h, stopped: sz.is_none(), last: 0 };
    let stopped = s.stopped;
    if !d.clients[ck].insert(session, Iface::ExtImageCopyCaptureSessionV1, ver, Data::CaptureSession(Box::new(s))) {
        return;
    }
    let c = &mut d.clients[ck];
    if stopped {
        ext_image_copy_capture_session_v1::evt::stopped(&mut c.conn, session);
    } else {
        send_constraints(c, session, w, h);
    }
}

pub fn create_frame(d: &mut Desk, ck: CKey, session: ObjId, frame: ObjId, ver: u32) {
    d.clients[ck].insert(frame, Iface::ExtImageCopyCaptureFrameV1, ver, Data::CaptureFrame(Box::new(Frame { session, buffer: None, captured: false })));
}

pub fn attach(d: &mut Desk, ck: CKey, frame: ObjId, buffer: ObjId) {
    if let Some(Obj { data: Data::CaptureFrame(f), .. }) = d.clients[ck].obj_mut(frame) {
        f.buffer = Some(buffer);
    }
}

fn fail(d: &mut Desk, ck: CKey, frame: ObjId, reason: u32) {
    if let Some(c) = d.clients.get_mut(ck) {
        ext_image_copy_capture_frame_v1::evt::failed(&mut c.conn, frame, reason);
    }
}

/// capture: waits for something new in the source, then the picture goes into the buffer.
pub fn capture(d: &mut Desk, ck: CKey, frame: ObjId) {
    use ext_image_copy_capture_frame_v1::error as err;
    let Some(Obj { data: Data::CaptureFrame(f), .. }) = d.clients[ck].obj_mut(frame) else { return };
    if f.captured {
        d.post_error(ck, frame, err::ALREADY_CAPTURED, "frame already captured");
        return;
    }
    f.captured = true;
    let (session, buf) = (f.session, f.buffer);
    let Some(buf) = buf else {
        d.post_error(ck, frame, err::NO_BUFFER, "no buffer attached");
        return;
    };
    let sess = match d.clients[ck].obj(session).map(|o| &o.data) {
        Some(Data::CaptureSession(s)) => Some((s.stopped, s.w, s.h, s.source)),
        _ => None,
    };
    let Some((stopped, w, h, source)) = sess else {
        fail(d, ck, frame, 2);
        return;
    };
    if stopped {
        fail(d, ck, frame, 2);
        return;
    }
    let buffer = match d.clients[ck].obj(buf).map(|o| &o.data) {
        Some(Data::Buffer(b)) => Some(b.clone()),
        _ => None,
    };
    let ok = buffer.as_ref().is_some_and(|b| {
        b.dmabuf.is_none() && b.solid.is_none() && (b.format == FMT_XRGB8888 || b.format == FMT_ARGB8888) && b.w == w && b.h == h && b.stride >= w * 4 && b.valid_for_pool()
    });
    let Some(buffer) = buffer.filter(|_| ok) else {
        fail(d, ck, frame, 1);
        return;
    };
    // Read: frames of ours on what it looks at (no game straight to the monitor).
    let now = d.now_ms().max(1);
    for oi in counter(d, source).0 {
        let o = &mut d.outputs[oi];
        if !crate::screencopy::captured(now, o.captured_at) {
            let r = o.rect();
            o.damage.add(r);
        }
        o.captured_at = now;
        o.wants_frame = true;
    }
    d.capture.pending.push(Pending { client: ck, frame, session, buffer });
}

/// The frame object went: its capture with it.
pub fn frame_gone(d: &mut Desk, ck: CKey, frame: ObjId) {
    d.capture.pending.retain(|p| !(p.client == ck && p.frame == frame));
}

/// After drawing (main loop): sizes that changed restart their sessions' constraints, gone
/// sources stop them, and every capture with something new gets its picture.
pub fn process(d: &mut Desk, b: &mut dyn Backend) {
    if d.capture.pending.is_empty() {
        return;
    }
    let pending = std::mem::take(&mut d.capture.pending);
    let mut shots: Vec<(usize, Option<(Vec<u32>, i32, i32)>)> = Vec::new();
    for p in pending {
        let alive = d.clients.get(p.client).is_some_and(|c| c.dead.is_none() && c.obj(p.frame).is_some());
        if !alive {
            continue;
        }
        let sess = match d.clients[p.client].obj(p.session).map(|o| &o.data) {
            Some(Data::CaptureSession(s)) => Some((s.source, s.w, s.h, s.last, s.stopped)),
            _ => None,
        };
        let Some((source, w, h, last, stopped)) = sess else {
            fail(d, p.client, p.frame, 2);
            continue;
        };
        if stopped {
            fail(d, p.client, p.frame, 2);
            continue;
        }
        // Gone, or another size now: stopped, or the new constraints and this frame failed.
        match size(d, source) {
            None => {
                set_session(d, p.client, p.session, |s| s.stopped = true);
                let c = &mut d.clients[p.client];
                ext_image_copy_capture_session_v1::evt::stopped(&mut c.conn, p.session);
                fail(d, p.client, p.frame, 2);
                continue;
            }
            Some((nw, nh)) if (nw, nh) != (w, h) => {
                set_session(d, p.client, p.session, |s| {
                    s.w = nw;
                    s.h = nh;
                    s.last = 0;
                });
                send_constraints(&mut d.clients[p.client], p.session, nw, nh);
                fail(d, p.client, p.frame, 1);
                continue;
            }
            _ => {}
        }
        let (outs, n) = counter(d, source);
        if last != 0 && n <= last {
            d.capture.pending.push(p);
            continue;
        }
        for &oi in &outs {
            if !shots.iter().any(|(o, _)| *o == oi) {
                let px = b.read_pixels(d, oi).or_else(|| Some(crate::render::render_offscreen(d, oi)));
                shots.push((oi, px));
            }
        }
        let shot = |oi: usize| shots.iter().find(|(o, _)| *o == oi).and_then(|(_, s)| s.as_ref());
        let done = match source {
            Source::All => {
                let Some((bounds, k)) = all_layout(d) else { continue };
                let outs: Vec<(Rect, f64, &(Vec<u32>, i32, i32))> =
                    (0..d.outputs.len()).filter_map(|oi| shot(oi).map(|s| (d.outputs[oi].rect(), d.outputs[oi].scale, s))).collect();
                p.buffer.write_pixels(|dst, stride| {
                    for iy in 0..h as usize {
                        let ly = bounds.y as f64 + (iy as f64 + 0.5) / k;
                        let row = &mut dst[iy * stride..iy * stride + w as usize];
                        row.fill(0xff00_0000);
                        for (or, os, (px, pw, ph)) in &outs {
                            if ly < or.y as f64 || ly >= or.y1() as f64 {
                                continue;
                            }
                            let sy = ((ly - or.y as f64) * os) as i32;
                            if sy < 0 || sy >= *ph {
                                continue;
                            }
                            let src = &px[(sy * pw) as usize..((sy + 1) * pw) as usize];
                            // The columns of this row on this output.
                            let x0 = (((or.x - bounds.x) as f64) * k).floor().max(0.0) as usize;
                            let x1 = ((((or.x1() - bounds.x) as f64) * k).ceil() as usize).min(w as usize);
                            for ix in x0..x1 {
                                let lx = bounds.x as f64 + (ix as f64 + 0.5) / k;
                                if lx < or.x as f64 || lx >= or.x1() as f64 {
                                    continue;
                                }
                                let sx = ((lx - or.x as f64) * os) as i32;
                                if sx >= 0 && sx < *pw {
                                    row[ix] = src[sx as usize] | 0xff00_0000;
                                }
                            }
                        }
                    }
                })
            }
            _ => {
                let Some((oi, r)) = region(d, source) else { continue };
                match shot(oi) {
                    Some((px, pw, ph)) if r.x1() <= *pw && r.y1() <= *ph && px.len() >= (*pw * *ph) as usize => p.buffer.write_pixels(|dst, stride| {
                        for row in 0..r.h as usize {
                            let s = (r.y as usize + row) * *pw as usize + r.x as usize;
                            let t = row * stride;
                            for (o, &v) in dst[t..t + r.w as usize].iter_mut().zip(&px[s..s + r.w as usize]) {
                                *o = v | 0xff00_0000;
                            }
                        }
                    }),
                    _ => false,
                }
            }
        };
        if !done {
            fail(d, p.client, p.frame, 0);
            continue;
        }
        set_session(d, p.client, p.session, |s| s.last = n.max(1));
        let c = &mut d.clients[p.client];
        ext_image_copy_capture_frame_v1::evt::transform(&mut c.conn, p.frame, 0);
        ext_image_copy_capture_frame_v1::evt::damage(&mut c.conn, p.frame, 0, 0, w, h);
        let ns = sys::now_ns();
        let sec = ns / 1_000_000_000;
        ext_image_copy_capture_frame_v1::evt::presentation_time(&mut c.conn, p.frame, (sec >> 32) as u32, sec as u32, (ns % 1_000_000_000) as u32);
        ext_image_copy_capture_frame_v1::evt::ready(&mut c.conn, p.frame);
    }
}

fn set_session(d: &mut Desk, ck: CKey, session: ObjId, f: impl FnOnce(&mut Session)) {
    if let Some(Obj { data: Data::CaptureSession(s), .. }) = d.clients.get_mut(ck).and_then(|c| c.obj_mut(session)) {
        f(s);
    }
}
