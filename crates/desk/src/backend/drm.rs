//! DRM/KMS output on the kernel's own ioctls (drm.h / drm_mode.h), no libdrm: every
//! connected connector gets a CRTC and its preferred mode, two dumb buffers and page flips
//! with an event. The frame is drawn into system memory (the renderers blend, and reading
//! write-combined video memory crawls) and only what changed is copied to the buffer being
//! flipped in, together with what that buffer missed while the other was shown.
//!
//! Legacy modesetting (SETCRTC + PAGE_FLIP) works on every driver.
//!
//! Direct scanout: when a monitor shows nothing but one fullscreen window whose picture is a
//! GPU buffer of the monitor's size (a game; render.rs `scanout_candidate`), that buffer is
//! made a framebuffer (PRIME import + ADDFB2 with its modifier) and flipped in as it is: no
//! frame drawn, read back or copied. The pointer goes on the CRTC's cursor plane meanwhile.
//! The client's buffer is released only once it is off the screen (Desk::on_screen). When
//! the monitor cannot show the buffer (its layout), it is composited as before.
//! `RESC_SCANOUT=0` turns it off.
//!
//! Each monitor's settings (monitors.rs) go on here: its mode, on or off, turned (the
//! frame is drawn upright and turned on the way into the buffer), a mirror of another one
//! (its frame scaled in), VRR (the CRTC's `VRR_ENABLED`) and HDR (10-bit buffers, the
//! connector's `max bpc`, `Colorspace` BT2020_RGB and `HDR_OUTPUT_METADATA` with PQ).
//! The properties go through the legacy property ioctls (an atomic driver commits them).
use crate::desk::Desk;
use crate::monitors::{self, Role};
use std::collections::HashMap;
use crate::geom::{Damage, Rect};
use std::os::fd::{AsFd, AsRawFd, OwnedFd, RawFd};
use sys::{ioc, ioctl_ptr, IOC_READ, IOC_WRITE};

const D: u8 = b'd';
const RW: u64 = IOC_READ | IOC_WRITE;
const SET_MASTER: u64 = ioc(0, D, 0x1e, 0);
const DROP_MASTER: u64 = ioc(0, D, 0x1f, 0);
const GET_CAP: u64 = ioc(RW, D, 0x0c, 16);
const GETRESOURCES: u64 = ioc(RW, D, 0xA0, 64);
const GETCRTC: u64 = ioc(RW, D, 0xA1, 104);
const SETCRTC: u64 = ioc(RW, D, 0xA2, 104);
const GETENCODER: u64 = ioc(RW, D, 0xA6, 20);
const GETCONNECTOR: u64 = ioc(RW, D, 0xA7, 80);
const ADDFB: u64 = ioc(RW, D, 0xAE, 28);
const RMFB: u64 = ioc(RW, D, 0xAF, 4);
const PAGE_FLIP: u64 = ioc(RW, D, 0xB0, 24);
const CREATE_DUMB: u64 = ioc(RW, D, 0xB2, 32);
const MAP_DUMB: u64 = ioc(RW, D, 0xB3, 16);
const DESTROY_DUMB: u64 = ioc(RW, D, 0xB4, 4);
const GETPROPERTY: u64 = ioc(RW, D, 0xAA, 64);
const GETPROPBLOB: u64 = ioc(RW, D, 0xAC, 16);
const OBJ_GETPROPERTIES: u64 = ioc(RW, D, 0xB9, 32);
const OBJ_SETPROPERTY: u64 = ioc(RW, D, 0xBA, 24);
const CREATEPROPBLOB: u64 = ioc(RW, D, 0xBD, 16);
const DESTROYPROPBLOB: u64 = ioc(RW, D, 0xBE, 4);
const PRIME_FD_TO_HANDLE: u64 = ioc(RW, D, 0x2e, 12);
const GEM_CLOSE: u64 = ioc(IOC_WRITE, D, 0x09, 8);
const ADDFB2: u64 = ioc(RW, D, 0xB8, 104);
const CURSOR: u64 = ioc(RW, D, 0xA3, 28);
const WAIT_VBLANK: u64 = ioc(RW, D, 0x3a, 24);
const VBLANK_RELATIVE: u32 = 0x1;
const VBLANK_EVENT: u32 = 0x400_0000;
const VBLANK_HIGH_CRTC_SHIFT: u32 = 1;
const VBLANK_HIGH_CRTC_MASK: u32 = 0x3e;
const EVENT_VBLANK: u32 = 1;
const CAP_CURSOR_WIDTH: u64 = 8;
const CAP_CURSOR_HEIGHT: u64 = 9;
const FB_MODIFIERS: u32 = 2;
const MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;
const CURSOR_BO: u32 = 1;
const CURSOR_MOVE: u32 = 2;
/// Scanout tried and refused this many times on a monitor: it composites from then on.
const SCAN_TRIES: u32 = 4;
const OBJ_CRTC: u32 = 0xcccc_cccc;
const OBJ_CONNECTOR: u32 = 0xc0c0_c0c0;
const PROP_ENUM: u32 = 1 << 3;
const PROP_BITMASK: u32 = 1 << 5;

const CAP_DUMB_BUFFER: u64 = 1;
const PAGE_FLIP_EVENT: u32 = 1;
const EVENT_FLIP_COMPLETE: u32 = 2;
const MODE_TYPE_PREFERRED: u32 = 1 << 3;
const CONNECTED: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ModeInfo {
    clock: u32,
    hdisplay: u16,
    hsync_start: u16,
    hsync_end: u16,
    htotal: u16,
    hskew: u16,
    vdisplay: u16,
    vsync_start: u16,
    vsync_end: u16,
    vtotal: u16,
    vscan: u16,
    vrefresh: u32,
    flags: u32,
    ty: u32,
    name: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CrtcReq {
    set_connectors_ptr: u64,
    count_connectors: u32,
    crtc_id: u32,
    fb_id: u32,
    x: u32,
    y: u32,
    gamma_size: u32,
    mode_valid: u32,
    mode: ModeInfo,
}

#[repr(C)]
#[derive(Default)]
struct CardRes {
    fb_id_ptr: u64,
    crtc_id_ptr: u64,
    connector_id_ptr: u64,
    encoder_id_ptr: u64,
    count_fbs: u32,
    count_crtcs: u32,
    count_connectors: u32,
    count_encoders: u32,
    min_width: u32,
    max_width: u32,
    min_height: u32,
    max_height: u32,
}

#[repr(C)]
#[derive(Default)]
struct GetConnector {
    encoders_ptr: u64,
    modes_ptr: u64,
    props_ptr: u64,
    prop_values_ptr: u64,
    count_modes: u32,
    count_props: u32,
    count_encoders: u32,
    encoder_id: u32,
    connector_id: u32,
    connector_type: u32,
    connector_type_id: u32,
    connection: u32,
    mm_width: u32,
    mm_height: u32,
    subpixel: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct GetEncoder {
    encoder_id: u32,
    encoder_type: u32,
    crtc_id: u32,
    possible_crtcs: u32,
    possible_clones: u32,
}

#[repr(C)]
#[derive(Default)]
struct FbCmd {
    fb_id: u32,
    width: u32,
    height: u32,
    pitch: u32,
    bpp: u32,
    depth: u32,
    handle: u32,
}

#[repr(C)]
#[derive(Default)]
struct PageFlip {
    crtc_id: u32,
    fb_id: u32,
    flags: u32,
    reserved: u32,
    user_data: u64,
}

#[repr(C)]
#[derive(Default)]
struct PrimeHandle {
    handle: u32,
    flags: u32,
    fd: i32,
}

#[repr(C)]
#[derive(Default)]
struct FbCmd2 {
    fb_id: u32,
    width: u32,
    height: u32,
    pixel_format: u32,
    flags: u32,
    handles: [u32; 4],
    pitches: [u32; 4],
    offsets: [u32; 4],
    modifier: [u64; 4],
}

#[repr(C)]
#[derive(Default)]
struct CursorCmd {
    flags: u32,
    crtc_id: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    handle: u32,
}

/// A client's buffer made a framebuffer (fb 0: the monitor cannot take it).
struct ScanFb {
    buf: std::rc::Weak<crate::shm::Buffer>,
    fb: u32,
    handles: Vec<u32>,
}

/// The CRTC's cursor plane while a buffer is scanned out: a dumb buffer we draw the pointer
/// into, what it shows and where.
struct HwCursor {
    handle: u32,
    pitch: u32,
    map: sys::Mmap,
    img: Vec<u32>,
    /// The next picture is drawn here (swapped with `img` when it differs).
    next: Vec<u32>,
    at: Rect,
    on: bool,
}

#[repr(C)]
#[derive(Default)]
struct CreateDumb {
    height: u32,
    width: u32,
    bpp: u32,
    flags: u32,
    handle: u32,
    pitch: u32,
    size: u64,
}

#[repr(C)]
#[derive(Default)]
struct MapDumb {
    handle: u32,
    pad: u32,
    offset: u64,
}

#[repr(C)]
#[derive(Default)]
struct GetProperty {
    values_ptr: u64,
    enum_blob_ptr: u64,
    prop_id: u32,
    flags: u32,
    name: [u8; 32],
    count_values: u32,
    count_enum_blobs: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PropEnum {
    value: u64,
    name: [u8; 32],
}

#[repr(C)]
#[derive(Default)]
struct GetBlob {
    blob_id: u32,
    length: u32,
    data: u64,
}

#[repr(C)]
#[derive(Default)]
struct ObjGetProps {
    props_ptr: u64,
    values_ptr: u64,
    count: u32,
    obj_id: u32,
    obj_type: u32,
}

#[repr(C)]
#[derive(Default)]
struct ObjSetProp {
    value: u64,
    prop_id: u32,
    obj_id: u32,
    obj_type: u32,
}

#[repr(C)]
#[derive(Default)]
struct CreateBlob {
    data: u64,
    length: u32,
    blob_id: u32,
}

/// struct hdr_output_metadata (static metadata type 1, CTA-861-G).
#[repr(C)]
#[derive(Default)]
struct HdrMetadata {
    metadata_type: u32,
    eotf: u8,
    kind: u8,
    primaries: [[u16; 2]; 3],
    white: [u16; 2],
    max_mastering: u16,
    min_mastering: u16,
    max_cll: u16,
    max_fall: u16,
}

// The kernel's sizes (x86_64 and aarch64 alike).
const _: () = assert!(std::mem::size_of::<GetProperty>() == 64);
const _: () = assert!(std::mem::size_of::<PropEnum>() == 40);
const _: () = assert!(std::mem::size_of::<GetBlob>() == 16);
const _: () = assert!(std::mem::size_of::<ObjGetProps>() == 32);
const _: () = assert!(std::mem::size_of::<ObjSetProp>() == 24);
const _: () = assert!(std::mem::size_of::<CreateBlob>() == 16);
const _: () = assert!(std::mem::size_of::<HdrMetadata>() == 32);
const _: () = assert!(std::mem::size_of::<ModeInfo>() == 68);
const _: () = assert!(std::mem::size_of::<CrtcReq>() == 104);
const _: () = assert!(std::mem::size_of::<CardRes>() == 64);
const _: () = assert!(std::mem::size_of::<GetConnector>() == 80);
const _: () = assert!(std::mem::size_of::<GetEncoder>() == 20);
const _: () = assert!(std::mem::size_of::<FbCmd>() == 28);
const _: () = assert!(std::mem::size_of::<PageFlip>() == 24);
const _: () = assert!(std::mem::size_of::<CreateDumb>() == 32);
const _: () = assert!(std::mem::size_of::<MapDumb>() == 16);

fn zero_mode() -> ModeInfo {
    unsafe { std::mem::zeroed() }
}

fn zero_crtc() -> CrtcReq {
    unsafe { std::mem::zeroed() }
}

/// drm_connector_type names, as the kernel and every compositor print them.
fn connector_name(ty: u32, id: u32) -> String {
    let n = match ty {
        1 => "VGA",
        2 => "DVI-I",
        3 => "DVI-D",
        4 => "DVI-A",
        5 => "Composite",
        6 => "SVIDEO",
        7 => "LVDS",
        8 => "Component",
        9 => "DIN",
        10 => "DP",
        11 => "HDMI-A",
        12 => "HDMI-B",
        13 => "TV",
        14 => "eDP",
        15 => "Virtual",
        16 => "DSI",
        17 => "DPI",
        18 => "Writeback",
        19 => "SPI",
        20 => "USB",
        _ => "Unknown",
    };
    format!("{n}-{id}")
}

struct DumbBuf {
    handle: u32,
    fb: u32,
    pitch: u32,
    map: sys::Mmap,
    /// What changed on screen while this buffer was not being drawn.
    missed: Damage,
}

pub struct Monitor {
    pub out_id: u32,
    pub name: String,
    conn: u32,
    crtc: u32,
    /// The CRTC's index among the card's (vblank requests name it so).
    pipe: u32,
    /// A vblank event asked for instead of a frame (nothing to draw): its frame callbacks
    /// go out when it comes.
    vblank_pending: bool,
    mode: ModeInfo,
    pub w: i32,
    pub h: i32,
    pub mm: Option<(f64, f64)>,
    pub refresh_mhz: i32,
    bufs: Vec<DumbBuf>,
    front: usize,
    flip_pending: bool,
    /// The mode is set (SETCRTC done since we got the device last).
    set: bool,
    /// The CRTC as it was before us, put back on exit.
    saved: CrtcReq,
    /// The whole frame in system memory (upright: `dims()`).
    shadow: Vec<u32>,
    /// Its modes (one per size and refresh) and the preferred one.
    modes: Vec<ModeInfo>,
    pref: usize,
    pub rot: u16,
    pub role: Role,
    /// The connector's properties as they were when it came, and the CRTC's VRR switch.
    props: HashMap<String, Prop>,
    vrr_prop: Option<u32>,
    pub vrr_cap: bool,
    pub hdr_cap: bool,
    pub vrr: bool,
    /// HDR: 10-bit buffers, PQ.
    pub deep: bool,
    /// When a frame last went out (ctl profile's frame gap).
    pub last_present: Option<std::time::Instant>,
    hdr_blob: u32,
    /// Flips asked for with older buffers are let go by (bumped whenever they change).
    gen: u32,
    /// Direct scanout: the client buffer on screen now (None: one of ours), the one a
    /// pending flip brings (Some(None): ours), whether frames are scanned out, refusals.
    shown: Option<usize>,
    pending_scan: Option<Option<usize>>,
    scanning: bool,
    scan_fails: u32,
    cursor: Option<HwCursor>,
    /// Frames drawn straight into the GPU's buffers for it (gpu `scan_export`), made
    /// framebuffers: no read back, no copy on the CPU. None: the dumb buffers.
    direct: Option<Direct>,
    /// It cannot (the export or ADDFB2 refused, the GPU failed): dumb buffers for good.
    direct_off: bool,
    /// The last frame went out of `direct` (switching kinds, the other is drawn whole).
    last_direct: bool,
    /// Direct frames the card would not show, in a row (three: dumb buffers for good).
    direct_fails: u32,
    /// The cursor plane refused the pointer: it is drawn into the frames from then on.
    cursor_fails: bool,
}

/// A monitor's GPU buffers as framebuffers, their GEM handles, what each missed, and the size
/// they are of.
struct Direct {
    fbs: Vec<u32>,
    handles: Vec<u32>,
    missed: Vec<Damage>,
    /// The panel's size, turn and depth they were made for.
    w: i32,
    h: i32,
    rot: u16,
    deep: bool,
}

impl Monitor {
    /// The desk's size of it (the panel turned).
    pub fn dims(&self) -> (i32, i32) {
        monitors::rot_dims(self.w, self.h, self.rot)
    }

    fn mode_list(&self) -> Vec<(i32, i32, i32)> {
        self.modes.iter().map(mode_triple).collect()
    }
}

fn mode_mhz(m: &ModeInfo) -> i32 {
    let total = m.htotal as u64 * m.vtotal as u64;
    if total > 0 {
        (m.clock as u64 * 1_000_000 / total) as i32
    } else {
        m.vrefresh as i32 * 1000
    }
}

fn mode_triple(m: &ModeInfo) -> (i32, i32, i32) {
    (m.hdisplay as i32, m.vdisplay as i32, mode_mhz(m))
}

/// A property of an object: its id, value, and what it may be (a range, an enum's names).
#[derive(Clone, Debug, Default)]
struct Prop {
    id: u32,
    value: u64,
    values: Vec<u64>,
    enums: Vec<(u64, String)>,
}

fn cstr(b: &[u8]) -> String {
    let n = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..n]).into_owned()
}

fn get_property(raw: RawFd, id: u32) -> Option<(String, Prop)> {
    let mut g = GetProperty { prop_id: id, ..Default::default() };
    unsafe { ioctl_ptr(raw, GETPROPERTY, &mut g).ok()? };
    let is_enum = g.flags & (PROP_ENUM | PROP_BITMASK) != 0;
    let mut values = vec![0u64; g.count_values as usize];
    let mut enums = vec![PropEnum { value: 0, name: [0; 32] }; if is_enum { g.count_enum_blobs as usize } else { 0 }];
    if !values.is_empty() || !enums.is_empty() {
        let mut g2 = GetProperty {
            prop_id: id,
            values_ptr: values.as_mut_ptr() as u64,
            count_values: values.len() as u32,
            enum_blob_ptr: if enums.is_empty() { 0 } else { enums.as_mut_ptr() as u64 },
            count_enum_blobs: enums.len() as u32,
            ..Default::default()
        };
        unsafe { ioctl_ptr(raw, GETPROPERTY, &mut g2).ok()? };
        values.truncate(g2.count_values as usize);
        enums.truncate(g2.count_enum_blobs as usize);
    }
    let enums = enums.iter().map(|e| (e.value, cstr(&e.name))).collect();
    Some((cstr(&g.name), Prop { id, value: 0, values, enums }))
}

/// Every property of object `obj` (a CRTC, a connector) by name.
fn obj_props(raw: RawFd, obj: u32, ty: u32) -> HashMap<String, Prop> {
    let mut out = HashMap::new();
    let mut g = ObjGetProps { obj_id: obj, obj_type: ty, ..Default::default() };
    if unsafe { ioctl_ptr(raw, OBJ_GETPROPERTIES, &mut g) }.is_err() {
        return out;
    }
    let n = g.count as usize;
    let mut ids = vec![0u32; n];
    let mut vals = vec![0u64; n];
    let mut g2 = ObjGetProps { props_ptr: ids.as_mut_ptr() as u64, values_ptr: vals.as_mut_ptr() as u64, count: n as u32, obj_id: obj, obj_type: ty };
    if unsafe { ioctl_ptr(raw, OBJ_GETPROPERTIES, &mut g2) }.is_err() {
        return out;
    }
    for i in 0..(g2.count as usize).min(n) {
        if let Some((name, mut p)) = get_property(raw, ids[i]) {
            p.value = vals[i];
            out.insert(name, p);
        }
    }
    out
}

fn set_prop(raw: RawFd, obj: u32, ty: u32, prop: u32, value: u64) -> std::io::Result<()> {
    let mut s = ObjSetProp { value, prop_id: prop, obj_id: obj, obj_type: ty };
    unsafe { ioctl_ptr(raw, OBJ_SETPROPERTY, &mut s).map(|_| ()) }
}

fn get_blob(raw: RawFd, id: u32) -> Option<Vec<u8>> {
    if id == 0 {
        return None;
    }
    let mut g = GetBlob { blob_id: id, ..Default::default() };
    unsafe { ioctl_ptr(raw, GETPROPBLOB, &mut g).ok()? };
    let mut data = vec![0u8; g.length as usize];
    let mut g2 = GetBlob { blob_id: id, length: g.length, data: data.as_mut_ptr() as u64 };
    unsafe { ioctl_ptr(raw, GETPROPBLOB, &mut g2).ok()? };
    data.truncate(g2.length as usize);
    Some(data)
}

/// The EDID says the monitor takes PQ (SMPTE ST 2084): a CTA-861 extension with an HDR
/// static metadata block whose EOTFs include it.
pub fn edid_takes_pq(edid: &[u8]) -> bool {
    for ext in edid.chunks(128).skip(1) {
        if ext.len() < 4 || ext[0] != 0x02 {
            continue;
        }
        let end = (ext[2] as usize).min(ext.len());
        let mut at = 4;
        while at < end {
            let (tag, len) = (ext[at] >> 5, (ext[at] & 31) as usize);
            if tag == 7 && len >= 2 && at + 2 < ext.len() && ext[at + 1] == 6 {
                return ext[at + 2] & 0b100 != 0;
            }
            at += 1 + len;
        }
    }
    false
}

/// A mirror's buffers: what they missed is the source's (the desk's) rects; this covers all.
const ALL: Rect = Rect { x: 0, y: 0, w: 1 << 15, h: 1 << 15 };

pub struct Drm {
    pub fd: OwnedFd,
    pub path: String,
    pub mons: Vec<Monitor>,
    pub paused: bool,
    /// The output kept with no monitor behind it (all unplugged).
    pub orphan: Option<u32>,
    /// Clients' buffers made framebuffers, by `Rc::as_ptr` (direct scanout).
    fbs: HashMap<usize, ScanFb>,
    /// The cursor plane's size.
    cursor_max: (i32, i32),
}

impl Drm {
    /// The first card with a connected monitor (`RESC_DRM_DEVICE` picks one).
    pub fn open() -> std::io::Result<Drm> {
        let mut tried = Vec::new();
        let paths: Vec<String> = match std::env::var("RESC_DRM_DEVICE") {
            Ok(p) => vec![p],
            Err(_) => {
                let dir = std::fs::read_dir("/dev/dri").map_err(|e| std::io::Error::new(e.kind(), format!("no /dev/dri ({e}): no GPU driver here")))?;
                let mut v: Vec<String> = dir
                    .filter_map(|e| e.ok())
                    .map(|e| e.path().to_string_lossy().into_owned())
                    .filter(|p| p.rsplit('/').next().map_or(false, |n| n.starts_with("card")))
                    .collect();
                v.sort();
                v
            }
        };
        for path in paths {
            match Self::open_one(&path) {
                Ok(d) if !d.mons.is_empty() => return Ok(d),
                Ok(_) => tried.push(format!("{path}: no monitor connected")),
                Err(e) => tried.push(format!("{path}: {e}")),
            }
        }
        Err(std::io::Error::new(std::io::ErrorKind::NotFound, if tried.is_empty() { "no /dev/dri/card*".into() } else { tried.join("; ") }))
    }

    fn open_one(path: &str) -> std::io::Result<Drm> {
        use std::os::unix::fs::OpenOptionsExt;
        let f = std::fs::OpenOptions::new().read(true).write(true).custom_flags(0o4000 | 0o2000000).open(path)?;
        let fd: OwnedFd = f.into();
        let raw = fd.as_raw_fd();
        // Opening a card no one drives makes us its master; when another one is, this asks.
        let _ = sys::ioctl_int(raw, SET_MASTER, 0);
        let mut cap = [CAP_DUMB_BUFFER, 0u64];
        unsafe { ioctl_ptr(raw, GET_CAP, cap.as_mut_ptr())? };
        if cap[1] == 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no dumb buffers"));
        }
        let cap_of = |c: u64| {
            let mut v = [c, 0u64];
            unsafe { ioctl_ptr(raw, GET_CAP, v.as_mut_ptr()) }.ok().map(|_| v[1] as i32).filter(|v| *v > 0 && *v <= 512)
        };
        let cursor_max = (cap_of(CAP_CURSOR_WIDTH).unwrap_or(64), cap_of(CAP_CURSOR_HEIGHT).unwrap_or(64));
        let mut drm = Drm { fd, path: path.to_string(), mons: Vec::new(), paused: false, orphan: None, fbs: HashMap::new(), cursor_max };
        drm.scan()?;
        Ok(drm)
    }

    /// The card's CRTCs and connectors.
    fn resources(&self) -> std::io::Result<(Vec<u32>, Vec<u32>)> {
        let raw = self.fd.as_raw_fd();
        let mut res = CardRes::default();
        unsafe { ioctl_ptr(raw, GETRESOURCES, &mut res)? };
        let mut crtcs = vec![0u32; res.count_crtcs as usize];
        let mut conns = vec![0u32; res.count_connectors as usize];
        let mut encs = vec![0u32; res.count_encoders as usize];
        let mut fbs = vec![0u32; res.count_fbs as usize];
        let mut res2 = CardRes {
            fb_id_ptr: fbs.as_mut_ptr() as u64,
            crtc_id_ptr: crtcs.as_mut_ptr() as u64,
            connector_id_ptr: conns.as_mut_ptr() as u64,
            encoder_id_ptr: encs.as_mut_ptr() as u64,
            count_fbs: fbs.len() as u32,
            count_crtcs: crtcs.len() as u32,
            count_connectors: conns.len() as u32,
            count_encoders: encs.len() as u32,
            ..Default::default()
        };
        unsafe { ioctl_ptr(raw, GETRESOURCES, &mut res2)? };
        crtcs.truncate(res2.count_crtcs as usize);
        conns.truncate(res2.count_connectors as usize);
        Ok((crtcs, conns))
    }

    /// Connected connectors, each with a free CRTC and its preferred mode.
    fn scan(&mut self) -> std::io::Result<()> {
        let (crtcs, conns) = self.resources()?;
        for cid in conns {
            if let Some(m) = self.probe(cid, &crtcs)? {
                self.mons.push(m);
            }
        }
        Ok(())
    }

    /// Connector `cid` as a monitor, if something is plugged into it and a CRTC is free.
    fn probe(&self, cid: u32, crtcs: &[u32]) -> std::io::Result<Option<Monitor>> {
        let raw = self.fd.as_raw_fd();
        let Some((c, modes, enc_ids)) = get_connector(raw, cid) else { return Ok(None) };
        if c.connection != CONNECTED || modes.is_empty() {
            return Ok(None);
        }
        let name = connector_name(c.connector_type, c.connector_type_id);
        let mode = *modes.iter().find(|m| m.ty & MODE_TYPE_PREFERRED != 0).unwrap_or(&modes[0]);
        // One mode per size and refresh (no interlaced ones), the preferred one first of its kind.
        let mut list: Vec<ModeInfo> = vec![mode];
        for m in &modes {
            if m.flags & (1 << 4) == 0 && !list.iter().any(|x| mode_triple(x) == mode_triple(m)) {
                list.push(*m);
            }
        }
        // The CRTC it is on now if free, else any free one its encoders can drive.
        let used: Vec<u32> = self.mons.iter().map(|m| m.crtc).collect();
        let mut cands: Vec<u32> = Vec::new();
        for &eid in std::iter::once(&c.encoder_id).chain(enc_ids.iter()) {
            if eid == 0 {
                continue;
            }
            let mut e = GetEncoder { encoder_id: eid, ..Default::default() };
            if unsafe { ioctl_ptr(raw, GETENCODER, &mut e) }.is_err() {
                continue;
            }
            if eid == c.encoder_id && e.crtc_id != 0 {
                cands.insert(0, e.crtc_id);
            }
            for (i, &k) in crtcs.iter().enumerate() {
                if e.possible_crtcs & (1 << i) != 0 {
                    cands.push(k);
                }
            }
        }
        let Some(crtc) = cands.into_iter().find(|k| !used.contains(k)) else {
            eprintln!("drm: {name}: no free CRTC");
            return Ok(None);
        };
        let mut saved = zero_crtc();
        saved.crtc_id = crtc;
        let _ = unsafe { ioctl_ptr(raw, GETCRTC, &mut saved) };
        let (w, h) = (mode.hdisplay as i32, mode.vdisplay as i32);
        let refresh_mhz = mode_mhz(&mode);
        let mm = (c.mm_width > 0 && c.mm_height > 0).then(|| (c.mm_width as f64, c.mm_height as f64));
        let bufs = vec![self.dumb(w, h, false)?, self.dumb(w, h, false)?];
        let props = obj_props(raw, cid, OBJ_CONNECTOR);
        let vrr_prop = obj_props(raw, crtc, OBJ_CRTC).get("VRR_ENABLED").map(|p| p.id);
        let vrr_cap = vrr_prop.is_some() && props.get("vrr_capable").map_or(false, |p| p.value == 1);
        let edid = props.get("EDID").and_then(|p| get_blob(raw, p.value as u32)).unwrap_or_default();
        let hdr_cap = props.contains_key("HDR_OUTPUT_METADATA") && edid_takes_pq(&edid);
        eprintln!(
            "drm: {name}: {} modes, VRR {}, HDR {}",
            list.len(),
            if vrr_cap { "yes" } else { "no" },
            if hdr_cap { "yes" } else { "no" }
        );
        Ok(Some(Monitor {
            modes: list,
            pref: 0,
            rot: 0,
            role: Role::Show,
            props,
            vrr_prop,
            vrr_cap,
            hdr_cap,
            vrr: false,
            deep: false,
            last_present: None,
            hdr_blob: 0,
            gen: 0,
            out_id: 0,
            name,
            conn: cid,
            crtc,
            pipe: crtcs.iter().position(|k| *k == crtc).unwrap_or(0) as u32,
            vblank_pending: false,
            mode,
            w,
            h,
            mm,
            refresh_mhz,
            bufs,
            front: 0,
            flip_pending: false,
            shown: None,
            pending_scan: None,
            scanning: false,
            scan_fails: 0,
            cursor: None,
            direct: None,
            direct_off: false,
            last_direct: false,
            direct_fails: 0,
            cursor_fails: false,
            set: false,
            saved,
            shadow: vec![0xff00_0000; (w * h) as usize],
        }))
    }

    /// A monitor plugged in or out (a uevent said so): new ones become outputs, gone ones
    /// stop being outputs (their windows move to the others). True when anything changed.
    pub fn hotplug(&mut self, d: &mut Desk) -> bool {
        let Ok((crtcs, conns)) = self.resources() else { return false };
        let raw = self.fd.as_raw_fd();
        let mut changed = false;
        // Gone: not connected any more (or the connector itself went, a DP-MST hub). Their
        // CRTCs are free for what is new; their outputs go once the new ones are there.
        let mut gone = Vec::new();
        let mut i = 0;
        while i < self.mons.len() {
            let cid = self.mons[i].conn;
            let still = conns.contains(&cid) && get_connector(raw, cid).map_or(false, |(c, m, _)| c.connection == CONNECTED && !m.is_empty());
            if still {
                i += 1;
                continue;
            }
            let m = self.mons.remove(i);
            eprintln!("kms: {} unplugged", m.name);
            if m.hdr_blob != 0 {
                let mut b = m.hdr_blob;
                let _ = unsafe { ioctl_ptr(raw, DESTROYPROPBLOB, &mut b) };
            }
            // The CRTC off: nothing scans out of buffers about to be freed.
            let mut req = zero_crtc();
            req.crtc_id = m.crtc;
            let _ = unsafe { ioctl_ptr(raw, SETCRTC, &mut req) };
            gone.push(m.out_id);
            self.free(m);
            changed = true;
        }
        for cid in conns {
            if self.mons.iter().any(|m| m.conn == cid) {
                continue;
            }
            match self.probe(cid, &crtcs) {
                Ok(Some(m)) => {
                    self.mons.push(m);
                    changed = true;
                }
                Ok(None) => {}
                Err(e) => eprintln!("drm: connector {cid}: {e}"),
            }
        }
        if changed && !self.mons.is_empty() {
            self.apply(d);
        }
        // The desk always keeps an output: with no monitor left, the last one stays (dark,
        // not drawn) until one is plugged in again.
        if let Some(keep) = self.orphan.take() {
            gone.push(keep);
        }
        for id in gone {
            if self.mons.is_empty() && self.orphan.is_none() {
                self.orphan = Some(id);
                continue;
            }
            if let Some(oi) = d.output_index(id) {
                d.remove_output(oi);
            }
        }
        changed
    }

    fn free(&self, mut m: Monitor) {
        for b in m.bufs.drain(..) {
            self.free_buf(b);
        }
    }

    /// A dumb buffer as a framebuffer: XRGB8888, or XRGB2101010 when `deep` (HDR).
    fn dumb(&self, w: i32, h: i32, deep: bool) -> std::io::Result<DumbBuf> {
        let raw = self.fd.as_raw_fd();
        let mut c = CreateDumb { width: w as u32, height: h as u32, bpp: 32, ..Default::default() };
        unsafe { ioctl_ptr(raw, CREATE_DUMB, &mut c)? };
        let depth = if deep { 30 } else { 24 };
        let mut fb = FbCmd { width: w as u32, height: h as u32, pitch: c.pitch, bpp: 32, depth, handle: c.handle, ..Default::default() };
        if let Err(e) = unsafe { ioctl_ptr(raw, ADDFB, &mut fb) } {
            let mut hd = c.handle;
            let _ = unsafe { ioctl_ptr(raw, DESTROY_DUMB, &mut hd) };
            return Err(e);
        }
        let mut m = MapDumb { handle: c.handle, ..Default::default() };
        unsafe { ioctl_ptr(raw, MAP_DUMB, &mut m)? };
        let map = sys::Mmap::map_at(self.fd.as_fd(), c.size as usize, m.offset, true, true)?;
        // Black, and everything missed: the first frame goes up whole.
        unsafe { std::ptr::write_bytes(map.ptr, 0, c.size as usize) };
        let mut missed = Damage::default();
        missed.add(Rect::new(0, 0, w, h));
        Ok(DumbBuf { handle: c.handle, fb: fb.fb_id, pitch: c.pitch, map, missed })
    }

    /// Draws output `oi` (monitor `mi`) and flips it in; with nothing to flip in yet, sets the mode.
    pub fn present(&mut self, d: &mut Desk, oi: usize, mi: usize) {
        if self.paused || self.mons[mi].flip_pending || self.mons[mi].vblank_pending {
            d.outputs[oi].frame_pending = true;
            return;
        }
        self.gc_fbs();
        self.sync_hw_cursor(d, oi, mi);
        if self.can_scan(mi) {
            if let Some((_, buf)) = crate::render::scanout_candidate(d, oi, self.cursor_max) {
                if self.scanout(d, oi, mi, buf) {
                    return;
                }
            }
        }
        // Back from scanout: our buffers are stale, the whole frame is drawn again.
        d.outputs[oi].scan_buf = None;
        let leaving = std::mem::take(&mut self.mons[mi].scanning);
        if leaving {
            eprintln!("drm: {}: direct scanout off", self.mons[mi].name);
            if !d.outputs[oi].hw_cursor {
                self.cursor_off(mi);
            }
        }
        // Nothing changed (a client only wants its frame callback, or what changed was on
        // another monitor): no frame drawn or flipped, the callbacks go out on the next vblank,
        // paced as frames would be.
        if !leaving && d.outputs[oi].damage.is_empty() && self.idle_tick(d, oi, mi) {
            return;
        }
        // Straight into the monitor's own buffers on the GPU, where it can.
        if self.direct_wanted(mi) && self.present_direct(d, oi, mi, leaving) {
            return;
        }
        // The dumb buffers go while the GPU's own are shown: made again when needed.
        if self.mons[mi].bufs.is_empty() {
            let (w, h, deep) = (self.mons[mi].w, self.mons[mi].h, self.mons[mi].deep);
            match (self.dumb(w, h, deep), self.dumb(w, h, deep)) {
                (Ok(mut a), Ok(mut b)) => {
                    a.missed.add(ALL);
                    b.missed.add(ALL);
                    self.mons[mi].bufs = vec![a, b];
                }
                (a, b) => {
                    eprintln!("drm: {}: no dumb buffers", self.mons[mi].name);
                    for x in [a, b].into_iter().flatten() {
                        self.free_buf(x);
                    }
                    return;
                }
            }
        }
        let mut dmg = super::take_damage(d, oi);
        let m = &mut self.mons[mi];
        let (ow, oh) = m.dims();
        // Back from direct frames: these buffers are stale, the whole frame is drawn again.
        let leaving = leaving || std::mem::take(&mut m.last_direct);
        if leaving {
            dmg.add(Rect::new(0, 0, ow, oh));
            for b in &mut m.bufs {
                b.missed.add(Rect::new(0, 0, m.w.max(m.h), m.w.max(m.h)));
            }
        }
        if m.shadow.len() != (ow * oh) as usize {
            m.shadow = vec![0xff00_0000; (ow * oh) as usize];
        }
        let mut cv = crate::render::Canvas { px: &mut m.shadow, w: ow, h: oh, stride: ow as usize };
        let painted = crate::render::render_output(d, oi, &mut cv, &dmg);
        let back = if m.set { 1 - m.front } else { m.front };
        let (rot, deep) = (m.rot, m.deep);
        let t_copy = std::time::Instant::now();
        for (i, b) in m.bufs.iter_mut().enumerate() {
            for r in &painted {
                b.missed.add(*r);
            }
            if i != back {
                continue;
            }
            let rects = std::mem::take(&mut b.missed);
            for r in &rects.rects {
                unsafe { monitors::copy_out(&m.shadow, ow, oh, *r, rot, b.map.ptr, b.pitch as usize, deep) };
            }
        }
        if crate::prof::on() {
            let name = &d.outputs[oi].name;
            crate::prof::since(&format!("{name} copy to monitor"), t_copy);
            let now = std::time::Instant::now();
            if let Some(t) = self.mons[mi].last_present {
                crate::prof::add(&format!("{name} frame gap"), (now - t).as_secs_f64() * 1000.0);
            }
            self.mons[mi].last_present = Some(now);
        }
        d.outputs[oi].frames += 1;
        let shown = self.show(mi, back);
        d.outputs[oi].frame_pending = shown && self.mons[mi].flip_pending;
        // Its mirrors.
        let name = self.mons[mi].name.clone();
        for j in 0..self.mons.len() {
            if self.mons[j].role == Role::Mirror(name.clone()) {
                self.feed_mirror(mi, j, &painted);
            }
        }
    }

    /// Whether monitor `mi`'s frames go straight into GPU buffers: not turned, not HDR (the
    /// CPU turns and widens those), mirrored by none, and not refused before. RESC_DIRECT=0:
    /// never.
    fn direct_wanted(&self, mi: usize) -> bool {
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *OFF.get_or_init(|| std::env::var("RESC_DIRECT").is_ok_and(|v| v == "0")) {
            return false;
        }
        let m = &self.mons[mi];
        !m.direct_off && !matches!(m.role, Role::Mirror(_)) && !self.mons.iter().any(|x| x.role == Role::Mirror(m.name.clone()))
    }

    /// A frame of output `oi` straight into a GPU buffer of monitor `mi`, flipped in. False:
    /// it could not (then never again for it); the dumb buffers take over from a whole frame.
    fn present_direct(&mut self, d: &mut Desk, oi: usize, mi: usize, leaving: bool) -> bool {
        let (pw, ph, rot, deep) = (self.mons[mi].w, self.mons[mi].h, self.mons[mi].rot, self.mons[mi].deep);
        // The frame upright (turned on the GPU into the panel's buffers).
        let (w, h) = self.mons[mi].dims();
        let full = Rect::new(0, 0, w, h);
        if self.mons[mi].direct.as_ref().map_or(true, |x| x.w != pw || x.h != ph || x.rot != rot || x.deep != deep) && !self.make_direct(d, oi, mi) {
            self.mons[mi].direct_off = true;
            return false;
        }
        let mut dmg = super::take_damage(d, oi);
        let m = &mut self.mons[mi];
        let fresh = leaving || !m.last_direct;
        let back = if m.set { 1 - m.front } else { m.front };
        let missed = {
            let dr = m.direct.as_mut().unwrap();
            if fresh {
                for x in &mut dr.missed {
                    x.add(full);
                }
                dmg.add(full);
            }
            std::mem::take(&mut dr.missed[back])
        };
        let t = std::time::Instant::now();
        let Some(painted) = crate::render::render_scan(d, oi, w, h, &dmg, back, &missed.rects) else {
            // The GPU failed: the CPU draws from now on, into the dumb buffers.
            eprintln!("drm: {}: direct frames off (the GPU failed)", self.mons[mi].name);
            self.drop_direct(mi);
            self.mons[mi].direct_off = true;
            let r = d.outputs[oi].rect();
            d.outputs[oi].damage.add(r);
            return false;
        };
        let m = &mut self.mons[mi];
        if let Some(dr) = m.direct.as_mut() {
            for (i, x) in dr.missed.iter_mut().enumerate() {
                if i != back {
                    for r in &painted {
                        x.add(*r);
                    }
                }
            }
        }
        m.last_direct = true;
        if crate::prof::on() {
            let name = &d.outputs[oi].name;
            crate::prof::since(&format!("{name} direct frame"), t);
            let now = std::time::Instant::now();
            if let Some(t) = self.mons[mi].last_present {
                crate::prof::add(&format!("{name} frame gap"), (now - t).as_secs_f64() * 1000.0);
            }
            self.mons[mi].last_present = Some(now);
        }
        d.outputs[oi].frames += 1;
        let shown = self.show(mi, back);
        d.outputs[oi].frame_pending = shown && self.mons[mi].flip_pending;
        if shown {
            self.mons[mi].direct_fails = 0;
        } else {
            self.mons[mi].direct_fails += 1;
            if self.mons[mi].direct_fails >= 3 {
                // The card will not show them: the dumb buffers, from a whole frame.
                eprintln!("drm: {}: direct frames off (not shown)", self.mons[mi].name);
                self.drop_direct(mi);
                self.mons[mi].direct_off = true;
                let r = d.outputs[oi].rect();
                d.outputs[oi].damage.add(r);
            }
        }
        true
    }

    /// Two GPU buffers for monitor `mi` (output `oi`) as framebuffers. False: not here.
    fn make_direct(&mut self, d: &mut Desk, oi: usize, mi: usize) -> bool {
        self.drop_direct(mi);
        let (w, h, name) = (self.mons[mi].w, self.mons[mi].h, self.mons[mi].name.clone());
        let (rot, deep) = (self.mons[mi].rot, self.mons[mi].deep);
        let id = d.outputs[oi].id;
        let Some(g) = d.gpu.as_mut() else { return false };
        let ex = match g.scan_export(id, w, h, 2, rot, deep) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("drm: {name}: no direct frames ({e})");
                return false;
            }
        };
        let raw = self.fd.as_raw_fd();
        let mut dr = Direct { fbs: Vec::new(), handles: Vec::new(), missed: vec![Damage::default(), Damage::default()], w, h, rot, deep };
        for e in &ex {
            let mut ph = PrimeHandle { fd: e.fd.as_raw_fd(), ..Default::default() };
            if let Err(err) = unsafe { ioctl_ptr(raw, PRIME_FD_TO_HANDLE, &mut ph) } {
                eprintln!("drm: {name}: no direct frames (PRIME import: {err})");
                self.close_handles(&dr.handles);
                self.rm_fbs(&dr.fbs);
                g.scan_free(id);
                return false;
            }
            dr.handles.push(ph.handle);
            let format = if deep { crate::dmabuf::XRGB2101010 } else { crate::dmabuf::XRGB8888 };
            let mut cmd = FbCmd2 { width: w as u32, height: h as u32, pixel_format: format, ..Default::default() };
            cmd.handles[0] = ph.handle;
            cmd.pitches[0] = e.stride;
            cmd.offsets[0] = e.offset;
            cmd.modifier[0] = e.modifier;
            cmd.flags = FB_MODIFIERS;
            let mut ok = unsafe { ioctl_ptr(raw, ADDFB2, &mut cmd) };
            if ok.is_err() {
                // Without modifiers: linear as the buffer says.
                cmd.flags = 0;
                cmd.modifier[0] = 0;
                ok = unsafe { ioctl_ptr(raw, ADDFB2, &mut cmd) };
            }
            if let Err(err) = ok {
                eprintln!("drm: {name}: no direct frames ({w}x{h}, pitch {}: ADDFB2: {err})", e.stride);
                self.close_handles(&dr.handles);
                self.rm_fbs(&dr.fbs);
                g.scan_free(id);
                return false;
            }
            dr.fbs.push(cmd.fb_id);
        }
        eprintln!("drm: {name}: frames go straight into GPU buffers ({w}x{h}, pitch {})", ex[0].stride);
        self.mons[mi].direct = Some(dr);
        true
    }

    fn rm_fbs(&self, fbs: &[u32]) {
        let raw = self.fd.as_raw_fd();
        for f in fbs {
            let mut id = *f;
            let _ = unsafe { ioctl_ptr(raw, RMFB, &mut id) };
        }
    }

    /// Monitor `mi`'s framebuffers of GPU buffers go (the buffers stay with the GPU until it
    /// makes new ones or goes).
    fn drop_direct(&mut self, mi: usize) {
        if let Some(dr) = self.mons[mi].direct.take() {
            self.rm_fbs(&dr.fbs);
            self.close_handles(&dr.handles);
            // One of them may have been on screen (removing it turns the CRTC off): the next
            // frame sets the mode again rather than flipping.
            self.mons[mi].set = false;
            self.mons[mi].flip_pending = false;
        }
        self.mons[mi].last_direct = false;
    }

    /// Puts buffer `back` of monitor `mi` on screen: the mode set first, else a page flip.
    /// False when it could not (the buffer then misses everything, for the next time).
    fn show(&mut self, mi: usize, back: usize) -> bool {
        let raw = self.fd.as_raw_fd();
        let m = &mut self.mons[mi];
        let fb = match &m.direct {
            Some(dr) if m.last_direct => dr.fbs[back],
            _ => m.bufs[back].fb,
        };
        if !m.set {
            let mut conn = m.conn;
            let mut req = zero_crtc();
            req.set_connectors_ptr = &mut conn as *mut u32 as u64;
            req.count_connectors = 1;
            req.crtc_id = m.crtc;
            req.fb_id = fb;
            req.mode_valid = 1;
            req.mode = m.mode;
            m.front = back;
            m.gen += 1;
            m.vblank_pending = false;
            m.flip_pending = false;
            m.shown = None;
            m.pending_scan = None;
            return match unsafe { ioctl_ptr(raw, SETCRTC, &mut req) } {
                Ok(_) => {
                    m.set = true;
                    true
                }
                Err(e) => {
                    eprintln!("drm: {}: setting {}x{} failed: {e}", m.name, m.w, m.h);
                    false
                }
            };
        }
        let user = mi as u64 | (m.gen as u64) << 32;
        let mut flip = PageFlip { crtc_id: m.crtc, fb_id: fb, flags: PAGE_FLIP_EVENT, user_data: user, ..Default::default() };
        match unsafe { ioctl_ptr(raw, PAGE_FLIP, &mut flip) } {
            Ok(_) => {
                m.flip_pending = true;
                m.pending_scan = Some(None);
                true
            }
            Err(e) => {
                // EBUSY and the like: the buffer stays unshown; redraw it next time.
                eprintln!("drm: {}: page flip: {e}", m.name);
                let all = if matches!(m.role, Role::Mirror(_)) { ALL } else { Rect::new(0, 0, m.w.max(m.h), m.w.max(m.h)) };
                match m.direct.as_mut().filter(|_| m.last_direct) {
                    Some(dr) => dr.missed[back].add(all),
                    None => m.bufs[back].missed.add(all),
                }
                false
            }
        }
    }

    /// Mirror `j` of monitor `src`: what changed on the source (`painted`, the source's
    /// rects), scaled into its buffer and flipped in when it can take a frame.
    fn feed_mirror(&mut self, src: usize, j: usize, painted: &[Rect]) {
        for b in &mut self.mons[j].bufs {
            for r in painted {
                b.missed.add(*r);
            }
        }
        if self.paused || self.mons[j].flip_pending {
            return;
        }
        let (sw, sh) = self.mons[src].dims();
        let shadow = std::mem::take(&mut self.mons[src].shadow);
        let m = &mut self.mons[j];
        let back = if m.set { 1 - m.front } else { m.front };
        let (dw, dh, deep) = (m.w, m.h, m.deep);
        let b = &mut m.bufs[back];
        let rects = std::mem::take(&mut b.missed);
        let any = !rects.rects.is_empty();
        for r in &rects.rects {
            unsafe { monitors::copy_mirror(&shadow, sw, sh, *r, b.map.ptr, b.pitch as usize, dw, dh, deep) };
        }
        self.mons[src].shadow = shadow;
        if any || !self.mons[j].set {
            self.show(j, back);
        }
    }

    /// The monitors as monitors.rs has them.
    pub fn info(&self) -> Vec<monitors::MonInfo> {
        self.mons
            .iter()
            .map(|m| monitors::MonInfo {
                name: m.name.clone(),
                modes: m.mode_list(),
                cur: mode_triple(&m.mode),
                rot: m.rot,
                on: m.role != Role::Off,
                mirror: match &m.role {
                    Role::Mirror(s) => Some(s.clone()),
                    _ => None,
                },
                vrr_cap: m.vrr_cap,
                vrr: m.vrr,
                hdr_cap: m.hdr_cap,
                hdr: m.deep,
            })
            .collect()
    }

    /// The CRTC of monitor `i` dark (its buffers stay; it is set again when shown).
    fn crtc_off(&mut self, i: usize) {
        let raw = self.fd.as_raw_fd();
        let m = &mut self.mons[i];
        let mut req = zero_crtc();
        req.crtc_id = m.crtc;
        let _ = unsafe { ioctl_ptr(raw, SETCRTC, &mut req) };
        m.set = false;
        m.flip_pending = false;
        m.gen += 1;
        m.vblank_pending = false;
    }

    fn set_vrr(&mut self, i: usize, on: bool) {
        let raw = self.fd.as_raw_fd();
        let m = &mut self.mons[i];
        let on = on && m.vrr_cap;
        if let Some(p) = m.vrr_prop {
            if on != m.vrr || on {
                if let Err(e) = set_prop(raw, m.crtc, OBJ_CRTC, p, on as u64) {
                    eprintln!("drm: {}: VRR: {e}", m.name);
                    m.vrr = false;
                    return;
                }
            }
        }
        m.vrr = on;
    }

    /// HDR signalling on the connector: 10 bits a channel, BT.2020, PQ static metadata
    /// (SDR white at 203 nits, so nothing goes brighter); off: back as it was.
    fn set_hdr_props(&mut self, i: usize, on: bool) {
        let raw = self.fd.as_raw_fd();
        let m = &mut self.mons[i];
        let cid = m.conn;
        if let Some(p) = m.props.get("max bpc") {
            let (lo, hi) = (p.values.first().copied().unwrap_or(8), p.values.get(1).copied().unwrap_or(16));
            let v = if on { 10u64.clamp(lo, hi.max(lo)) } else { p.value };
            let _ = set_prop(raw, cid, OBJ_CONNECTOR, p.id, v);
        }
        if let Some(p) = m.props.get("Colorspace") {
            let want = if on { "BT2020_RGB" } else { "Default" };
            if let Some((v, _)) = p.enums.iter().find(|e| e.1 == want) {
                let _ = set_prop(raw, cid, OBJ_CONNECTOR, p.id, *v);
            }
        }
        let Some(p) = m.props.get("HDR_OUTPUT_METADATA").cloned() else { return };
        let old = m.hdr_blob;
        m.hdr_blob = 0;
        if on {
            let md = HdrMetadata {
                metadata_type: 0,
                eotf: 2,
                kind: 0,
                // BT.2020 primaries and D65, in 0.00002.
                primaries: [[35400, 14600], [8500, 39850], [6550, 2300]],
                white: [15635, 16450],
                max_mastering: 1000,
                min_mastering: 50,
                max_cll: monitors::SDR_WHITE as u16,
                max_fall: monitors::SDR_WHITE as u16,
            };
            let mut c = CreateBlob { data: &md as *const HdrMetadata as u64, length: std::mem::size_of::<HdrMetadata>() as u32, blob_id: 0 };
            if unsafe { ioctl_ptr(raw, CREATEPROPBLOB, &mut c) }.is_ok() {
                m.hdr_blob = c.blob_id;
            }
        }
        if let Err(e) = set_prop(raw, cid, OBJ_CONNECTOR, p.id, m.hdr_blob as u64) {
            eprintln!("drm: {}: HDR metadata: {e}", m.name);
        }
        if old != 0 {
            let mut b = old;
            let _ = unsafe { ioctl_ptr(raw, DESTROYPROPBLOB, &mut b) };
        }
    }

    /// Applies the monitor settings (monitors.rs): each one's role (Win+P), mode, rotation,
    /// VRR and HDR; outputs come and go with them.
    pub fn apply(&mut self, d: &mut Desk) {
        let names: Vec<String> = self.mons.iter().map(|m| m.name.clone()).collect();
        // No main one chosen: the first monitor (it stays so while others come and go).
        if d.display_cfg.primary.is_none() {
            d.display_cfg.primary = names.first().cloned();
        }
        let want = monitors::roles(&names, &d.display_cfg.mons, d.display_cfg.primary.as_deref(), d.display_cfg.project);
        let mut gone = Vec::new();
        for (i, role) in want.into_iter().enumerate() {
            let cfg = d.display_cfg.mons.get(&names[i]).cloned().unwrap_or_default();
            if role == Role::Off {
                if self.mons[i].role != Role::Off {
                    self.crtc_off(i);
                    if self.mons[i].deep {
                        self.set_hdr_props(i, false);
                    }
                }
                if self.mons[i].out_id != 0 {
                    gone.push(self.mons[i].out_id);
                    self.mons[i].out_id = 0;
                }
                self.mons[i].role = role;
                continue;
            }
            // The mode and the buffers' depth.
            let list = self.mons[i].mode_list();
            let mode = self.mons[i].modes[monitors::pick_mode(&list, cfg.mode, self.mons[i].pref)];
            let hdr = cfg.hdr && self.mons[i].hdr_cap;
            let (w, h) = (mode.hdisplay as i32, mode.vdisplay as i32);
            let m = &self.mons[i];
            if (w, h) != (m.w, m.h) || hdr != m.deep || m.role == Role::Off {
                match (self.dumb(w, h, hdr), self.dumb(w, h, hdr)) {
                    (Ok(a), Ok(b)) => {
                        let old = std::mem::replace(&mut self.mons[i].bufs, vec![a, b]);
                        let m = &mut self.mons[i];
                        m.w = w;
                        m.h = h;
                        m.deep = hdr;
                        m.set = false;
                        m.front = 0;
                        m.gen += 1;
                        m.vblank_pending = false;
                        m.flip_pending = false;
                        m.shown = None;
                        m.pending_scan = None;
                        m.scan_fails = 0;
                        for b in old {
                            self.free_buf(b);
                        }
                    }
                    (a, b) => {
                        eprintln!("drm: {}: no {}x{}{} buffers", names[i], w, h, if hdr { " 10-bit" } else { "" });
                        for x in [a, b].into_iter().flatten() {
                            self.free_buf(x);
                        }
                        continue;
                    }
                }
            }
            if mode_triple(&mode) != mode_triple(&self.mons[i].mode) {
                self.mons[i].mode = mode;
                self.mons[i].refresh_mhz = mode_mhz(&mode);
                self.mons[i].set = false;
            }
            if self.mons[i].hdr_cap && (hdr || self.mons[i].hdr_blob != 0) {
                self.set_hdr_props(i, hdr);
                self.mons[i].set = false;
            }
            self.set_vrr(i, cfg.vrr);
            let turned = (self.mons[i].rot % 180 == 90) != (cfg.rot % 180 == 90);
            self.mons[i].rot = cfg.rot;
            let (ow, oh) = self.mons[i].dims();
            if self.mons[i].shadow.len() != (ow * oh) as usize || turned {
                self.mons[i].shadow = vec![0xff00_0000; (ow * oh) as usize];
            }
            let mirror = matches!(role, Role::Mirror(_));
            for b in &mut self.mons[i].bufs {
                if mirror {
                    // Bars around the scaled picture: black, once.
                    unsafe { std::ptr::write_bytes(b.map.ptr, 0, b.map.len) };
                }
                b.missed.add(ALL);
            }
            match &role {
                Role::Show => match d.output_index(self.mons[i].out_id).filter(|_| self.mons[i].out_id != 0) {
                    Some(oi) => {
                        if (d.outputs[oi].pw, d.outputs[oi].ph) != (ow, oh) || turned {
                            d.reshape_output(oi, ow, oh, turned);
                        }
                        d.outputs[oi].refresh_mhz = self.mons[i].refresh_mhz;
                    }
                    None => {
                        self.mons[i].out_id = add_output(d, &self.mons[i], &self.path);
                    }
                },
                _ => {
                    if self.mons[i].out_id != 0 {
                        gone.push(self.mons[i].out_id);
                        self.mons[i].out_id = 0;
                    }
                }
            }
            self.mons[i].role = role;
        }
        for id in gone {
            if let Some(oi) = d.output_index(id) {
                if d.outputs.len() > 1 {
                    d.remove_output(oi);
                }
            }
        }
        crate::layout::relayout(d);
        for o in d.outputs.iter_mut() {
            o.frame_pending = false;
        }
        d.damage_all();
    }

    fn free_buf(&self, b: DumbBuf) {
        let raw = self.fd.as_raw_fd();
        let mut fb = b.fb;
        let _ = unsafe { ioctl_ptr(raw, RMFB, &mut fb) };
        let mut hd = b.handle;
        drop(b.map);
        let _ = unsafe { ioctl_ptr(raw, DESTROY_DUMB, &mut hd) };
    }

    /// Reads DRM events: a finished flip frees its output for the next frame.
    pub fn dispatch(&mut self, d: &mut Desk) {
        let raw = self.fd.as_raw_fd();
        let mut buf = [0u8; 1024];
        loop {
            let n = unsafe { libc_read(raw, &mut buf) };
            if n <= 0 {
                return;
            }
            let mut at = 0usize;
            let mut spare: Vec<DumbBuf> = Vec::new();
            while at + 8 <= n as usize {
                let ty = u32::from_ne_bytes(buf[at..at + 4].try_into().unwrap());
                let len = u32::from_ne_bytes(buf[at + 4..at + 8].try_into().unwrap()) as usize;
                if len < 8 || at + len > n as usize {
                    break;
                }
                if ty == EVENT_VBLANK && len >= 16 {
                    let user = u64::from_ne_bytes(buf[at + 8..at + 16].try_into().unwrap());
                    let (mi, gen) = ((user & 0xffff_ffff) as usize, (user >> 32) as u32);
                    if let Some(m) = self.mons.get_mut(mi).filter(|m| m.gen == gen && m.vblank_pending) {
                        m.vblank_pending = false;
                        if let Some(oi) = (m.out_id != 0).then(|| d.output_index(m.out_id)).flatten() {
                            d.outputs[oi].frame_pending = false;
                            crate::render::frames_done(d, oi);
                        }
                    }
                }
                if ty == EVENT_FLIP_COMPLETE && len >= 16 {
                    let user = u64::from_ne_bytes(buf[at + 8..at + 16].try_into().unwrap());
                    let (mi, gen) = ((user & 0xffff_ffff) as usize, (user >> 32) as u32);
                    if let Some(m) = self.mons.get_mut(mi).filter(|m| m.gen == gen && m.flip_pending) {
                        m.flip_pending = false;
                        // Ours flipped in, or a client's buffer (ours then stay as they were).
                        let came = m.pending_scan.take().flatten();
                        if came.is_none() {
                            m.front = 1 - m.front;
                        }
                        m.shown = came;
                        // The GPU's own buffer is up: the dumb ones (and the frame in memory)
                        // are not needed while it lasts.
                        if m.last_direct && came.is_none() && !m.bufs.is_empty() {
                            spare.extend(std::mem::take(&mut m.bufs));
                            m.shadow = Vec::new();
                        }
                        if m.out_id != 0 {
                            if let Some(oi) = d.output_index(m.out_id) {
                                d.outputs[oi].frame_pending = false;
                            }
                        }
                        if let Role::Mirror(src) = m.role.clone() {
                            if let Some(si) = self.mons.iter().position(|x| x.name == src) {
                                self.feed_mirror(si, mi, &[]);
                            }
                        }
                    }
                }
                at += len;
            }
            for b in spare {
                self.free_buf(b);
            }
            self.release_off_screen(d);
        }
    }

    // -------------------------------------------------------------- direct scanout

    fn can_scan(&self, mi: usize) -> bool {
        let m = &self.mons[mi];
        let mirrored = self.mons.iter().any(|x| x.role == Role::Mirror(m.name.clone()));
        crate::render::SCANOUT.load(std::sync::atomic::Ordering::Relaxed) && m.set && m.rot == 0 && !m.deep && m.role == Role::Show && !mirrored && m.scan_fails < SCAN_TRIES
    }

    /// Client buffer `buf` flipped in on monitor `mi` (output `oi`) as it is. False: it
    /// cannot be (the frame is drawn as usual then).
    fn scanout(&mut self, d: &mut Desk, oi: usize, mi: usize, buf: std::rc::Rc<crate::shm::Buffer>) -> bool {
        let key = std::rc::Rc::as_ptr(&buf) as usize;
        if !self.fbs.contains_key(&key) {
            let f = self.import(&buf);
            self.fbs.insert(key, f);
        }
        let fb = self.fbs[&key].fb;
        if fb == 0 {
            self.mons[mi].scan_fails += 1;
            return false;
        }
        let raw = self.fd.as_raw_fd();
        let _ = super::take_damage(d, oi);
        if !self.mons[mi].scanning {
            eprintln!("drm: {}: direct scanout on", self.mons[mi].name);
            self.mons[mi].scanning = true;
        }
        let _ = self.cursor_plane(d, oi, mi);
        d.outputs[oi].scan_buf = Some(buf.clone());
        let m = &mut self.mons[mi];
        if m.shown == Some(key) {
            // That picture is up already (only the pointer moved).
            d.outputs[oi].frame_pending = false;
            crate::render::frames_done(d, oi);
            return true;
        }
        let user = mi as u64 | (m.gen as u64) << 32;
        let mut flip = PageFlip { crtc_id: m.crtc, fb_id: fb, flags: PAGE_FLIP_EVENT, user_data: user, ..Default::default() };
        match unsafe { ioctl_ptr(raw, PAGE_FLIP, &mut flip) } {
            Ok(_) => {
                m.flip_pending = true;
                m.pending_scan = Some(Some(key));
                d.on_screen.entry(key).or_insert(None);
                if crate::prof::on() {
                    let now = std::time::Instant::now();
                    if let Some(t) = m.last_present {
                        crate::prof::add(&format!("{} frame gap", d.outputs[oi].name), (now - t).as_secs_f64() * 1000.0);
                    }
                    m.last_present = Some(now);
                    crate::prof::add(&format!("{} scanout", d.outputs[oi].name), 0.0);
                }
                d.outputs[oi].frames += 1;
                d.outputs[oi].frame_pending = true;
                crate::render::frames_done(d, oi);
                true
            }
            Err(e) => {
                eprintln!("drm: {}: scanout flip refused ({e}): composited", m.name);
                m.scan_fails += 1;
                if let Some(f) = self.fbs.get_mut(&key) {
                    let mut id = f.fb;
                    let _ = unsafe { ioctl_ptr(raw, RMFB, &mut id) };
                    f.fb = 0;
                }
                false
            }
        }
    }

    /// A client's dma-buf as a framebuffer (fb 0 when the card cannot show it).
    fn import(&self, b: &std::rc::Rc<crate::shm::Buffer>) -> ScanFb {
        let raw = self.fd.as_raw_fd();
        let mut out = ScanFb { buf: std::rc::Rc::downgrade(b), fb: 0, handles: Vec::new() };
        let Some(dm) = b.dmabuf.as_ref() else { return out };
        let format = match dm.format {
            crate::dmabuf::ARGB8888 | crate::dmabuf::XRGB8888 => crate::dmabuf::XRGB8888,
            crate::dmabuf::ABGR8888 | crate::dmabuf::XBGR8888 => crate::dmabuf::XBGR8888,
            _ => return out,
        };
        let mut cmd = FbCmd2 { width: dm.w as u32, height: dm.h as u32, pixel_format: format, ..Default::default() };
        for (i, p) in dm.planes.iter().enumerate().take(4) {
            let mut ph = PrimeHandle { fd: p.fd.as_raw_fd(), ..Default::default() };
            if let Err(e) = unsafe { ioctl_ptr(raw, PRIME_FD_TO_HANDLE, &mut ph) } {
                eprintln!("drm: scanout: importing a buffer: {e}");
                self.close_handles(&out.handles);
                out.handles.clear();
                return out;
            }
            if !out.handles.contains(&ph.handle) {
                out.handles.push(ph.handle);
            }
            cmd.handles[i] = ph.handle;
            cmd.pitches[i] = p.stride;
            cmd.offsets[i] = p.offset;
            if dm.modifier != MOD_INVALID {
                cmd.modifier[i] = dm.modifier;
            }
        }
        if dm.modifier != MOD_INVALID {
            cmd.flags = FB_MODIFIERS;
        }
        match unsafe { ioctl_ptr(raw, ADDFB2, &mut cmd) } {
            Ok(_) => out.fb = cmd.fb_id,
            Err(e) => {
                eprintln!("drm: scanout: {}x{} buffer (modifier {:#x}) is no framebuffer: {e}", dm.w, dm.h, dm.modifier);
                self.close_handles(&out.handles);
                out.handles.clear();
            }
        }
        out
    }

    fn close_handles(&self, hs: &[u32]) {
        let raw = self.fd.as_raw_fd();
        for h in hs {
            let mut c = [*h, 0u32];
            let _ = unsafe { ioctl_ptr(raw, GEM_CLOSE, c.as_mut_ptr()) };
        }
    }

    /// Framebuffers of buffers that are gone and off every screen.
    fn gc_fbs(&mut self) {
        let live: Vec<usize> = self.mons.iter().flat_map(|m| [m.shown, m.pending_scan.flatten()]).flatten().collect();
        let dead: Vec<usize> = self.fbs.iter().filter(|(k, f)| f.buf.strong_count() == 0 && !live.contains(k)).map(|(k, _)| *k).collect();
        let raw = self.fd.as_raw_fd();
        for k in dead {
            if let Some(f) = self.fbs.remove(&k) {
                if f.fb != 0 {
                    let mut id = f.fb;
                    let _ = unsafe { ioctl_ptr(raw, RMFB, &mut id) };
                }
                self.close_handles(&f.handles);
            }
        }
    }

    /// Clients' buffers no monitor shows any more: their held back releases go out.
    fn release_off_screen(&mut self, d: &mut Desk) {
        let live: Vec<usize> = self.mons.iter().flat_map(|m| [m.shown, m.pending_scan.flatten()]).flatten().collect();
        let gone: Vec<usize> = d.on_screen.keys().copied().filter(|k| !live.contains(k)).collect();
        for k in gone {
            if let Some(Some((ck, obj))) = d.on_screen.remove(&k) {
                crate::server::send_release(d, ck, obj);
            }
        }
    }

    /// The pointer on monitor `mi`'s cursor plane (drawn as on output `oi`). False: the card
    /// refused it.
    fn cursor_plane(&mut self, d: &Desk, oi: usize, mi: usize) -> bool {
        let raw = self.fd.as_raw_fd();
        let (cw, ch) = self.cursor_max;
        if self.mons[mi].cursor.is_none() {
            let mut c = CreateDumb { width: cw as u32, height: ch as u32, bpp: 32, ..Default::default() };
            if unsafe { ioctl_ptr(raw, CREATE_DUMB, &mut c) }.is_err() {
                return false;
            }
            let mut mp = MapDumb { handle: c.handle, ..Default::default() };
            if unsafe { ioctl_ptr(raw, MAP_DUMB, &mut mp) }.is_err() {
                return false;
            }
            let Ok(map) = sys::Mmap::map_at(self.fd.as_fd(), c.size as usize, mp.offset, true, true) else { return false };
            self.mons[mi].cursor = Some(HwCursor { handle: c.handle, pitch: c.pitch, map, img: Vec::new(), next: Vec::new(), at: Rect::default(), on: false });
        }
        let (mw, mh) = (self.mons[mi].w, self.mons[mi].h);
        let crtc = self.mons[mi].crtc;
        let Some(c) = self.mons[mi].cursor.as_mut() else { return false };
        // Drawn into the spare image, kept between calls (no allocation per move).
        let mut img = std::mem::take(&mut c.next);
        img.resize((cw * ch) as usize, 0);
        let at = {
            let mut cv = crate::render::Canvas { px: &mut img, w: cw, h: ch, stride: cw as usize };
            crate::render::draw_cursor_plane(d, oi, &mut cv)
        };
        if at.is_empty() || !at.overlaps(&Rect::new(0, 0, mw, mh)) {
            c.next = img;
            if c.on {
                let mut cmd = CursorCmd { flags: CURSOR_BO, crtc_id: crtc, ..Default::default() };
                let _ = unsafe { ioctl_ptr(raw, CURSOR, &mut cmd) };
                c.on = false;
            }
            return true;
        }
        let changed = img != c.img;
        if changed {
            for y in 0..ch as usize {
                unsafe { std::ptr::copy_nonoverlapping(img.as_ptr().add(y * cw as usize), c.map.ptr.add(y * c.pitch as usize) as *mut u32, cw as usize) };
            }
            c.next = std::mem::replace(&mut c.img, img);
        } else {
            c.next = img;
        }
        if changed || !c.on {
            let mut cmd = CursorCmd { flags: CURSOR_BO | CURSOR_MOVE, crtc_id: crtc, x: at.x, y: at.y, width: cw as u32, height: ch as u32, handle: c.handle };
            if unsafe { ioctl_ptr(raw, CURSOR, &mut cmd) }.is_err() {
                c.img.clear();
                return false;
            }
            c.on = true;
            c.at = at;
        } else if (at.x, at.y) != (c.at.x, c.at.y) {
            let mut cmd = CursorCmd { flags: CURSOR_MOVE, crtc_id: crtc, x: at.x, y: at.y, ..Default::default() };
            if unsafe { ioctl_ptr(raw, CURSOR, &mut cmd) }.is_err() {
                return false;
            }
            c.at = at;
        }
        true
    }

    /// A vblank event asked for on monitor `mi` instead of a frame, when its buffers need
    /// nothing (shown as itself, the mode set, the way frames go unchanged). False: a frame.
    fn idle_tick(&mut self, d: &mut Desk, oi: usize, mi: usize) -> bool {
        let wanted = self.direct_wanted(mi);
        let m = &self.mons[mi];
        if !m.set || m.role != Role::Show || m.last_direct != wanted || (wanted && m.direct.is_none()) {
            return false;
        }
        let ty = VBLANK_RELATIVE | VBLANK_EVENT | ((m.pipe << VBLANK_HIGH_CRTC_SHIFT) & VBLANK_HIGH_CRTC_MASK);
        let mut req = [0u8; 24];
        req[0..4].copy_from_slice(&ty.to_ne_bytes());
        req[4..8].copy_from_slice(&1u32.to_ne_bytes());
        req[8..16].copy_from_slice(&(mi as u64 | (m.gen as u64) << 32).to_ne_bytes());
        if unsafe { ioctl_ptr(self.fd.as_raw_fd(), WAIT_VBLANK, &mut req) }.is_err() {
            return false;
        }
        let _ = super::take_damage(d, oi);
        self.mons[mi].vblank_pending = true;
        d.outputs[oi].frame_pending = true;
        if crate::prof::on() {
            crate::prof::add(&format!("{} idle tick", d.outputs[oi].name), 0.0);
        }
        true
    }

    /// Whether monitor `mi` (output `oi`) shows the pointer on its cursor plane rather than in
    /// our frames: upright, SDR (the plane is 8-bit sRGB), shown as itself and mirrored
    /// nowhere (a mirror copies our frame), the pointer no bigger than the plane, the plane
    /// never refused. `RESC_HWCURSOR=0`: never.
    fn hw_cursor_wanted(&self, d: &Desk, oi: usize, mi: usize) -> bool {
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *OFF.get_or_init(|| std::env::var("RESC_HWCURSOR").is_ok_and(|v| v == "0")) || self.paused {
            return false;
        }
        let m = &self.mons[mi];
        if m.cursor_fails || m.rot != 0 || m.deep || m.role != Role::Show || self.mons.iter().any(|x| x.role == Role::Mirror(m.name.clone())) {
            return false;
        }
        let o = &d.outputs[oi];
        // A stream wants the pointer in its picture: it is in our frames then.
        if crate::screencopy::captured(d.now_ms(), o.stream_cursor_at) {
            return false;
        }
        let cur = crate::render::Xf::new(o.x, o.y, o.scale).r(crate::render::cursor_rect(d));
        cur.w <= self.cursor_max.0 && cur.h <= self.cursor_max.1
    }

    /// Moves the pointer between the cursor plane and our frames when it should: the frames
    /// get it (or lose it) through damage where it is and was.
    fn sync_hw_cursor(&mut self, d: &mut Desk, oi: usize, mi: usize) {
        let want = self.hw_cursor_wanted(d, oi, mi);
        let o = &mut d.outputs[oi];
        if want == o.hw_cursor {
            return;
        }
        o.hw_cursor = want;
        let r = o.rect();
        for x in [d.cursor_drawn, crate::render::cursor_rect(d)] {
            let i = r.intersect(&x);
            if !i.is_empty() {
                d.outputs[oi].damage.add(i.inflate(1).intersect(&r));
            }
        }
        if want {
            d.outputs[oi].cursor_dirty = true;
        } else if !self.mons[mi].scanning {
            self.cursor_off(mi);
        }
    }

    /// The pointer moved or changed on output `oi` (shown by monitor `mi`'s cursor plane).
    pub fn cursor(&mut self, d: &mut Desk, oi: usize, mi: usize) {
        if self.paused {
            return;
        }
        self.sync_hw_cursor(d, oi, mi);
        if d.outputs[oi].hw_cursor && !self.cursor_plane(d, oi, mi) {
            eprintln!("drm: {}: the cursor plane refused the pointer; drawn into the frames", self.mons[mi].name);
            self.mons[mi].cursor_fails = true;
            self.sync_hw_cursor(d, oi, mi);
        }
    }

    /// The pointer as the cursor plane shows it, blended into `px` (`w`×`h`, a frame read
    /// back without it): what the screen looks like.
    pub fn blend_cursor(&self, mi: usize, px: &mut [u32], w: i32, h: i32) {
        let m = &self.mons[mi];
        let Some(c) = m.cursor.as_ref().filter(|c| c.on && !c.img.is_empty()) else { return };
        let (cw, ch) = self.cursor_max;
        for y in 0..ch {
            let fy = c.at.y + y;
            if fy < 0 || fy >= h {
                continue;
            }
            for x in 0..cw {
                let fx = c.at.x + x;
                if fx < 0 || fx >= w {
                    continue;
                }
                let dp = &mut px[(fy * w + fx) as usize];
                *dp = crate::render::blend(*dp, c.img[(y * cw + x) as usize]);
            }
        }
    }

    fn cursor_off(&mut self, mi: usize) {
        let raw = self.fd.as_raw_fd();
        let crtc = self.mons[mi].crtc;
        if let Some(c) = self.mons[mi].cursor.as_mut().filter(|c| c.on) {
            let mut cmd = CursorCmd { flags: CURSOR_BO, crtc_id: crtc, ..Default::default() };
            let _ = unsafe { ioctl_ptr(raw, CURSOR, &mut cmd) };
            c.on = false;
            c.img.clear();
        }
    }

    /// Another session takes the screen (VT switch): give up being master.
    pub fn pause(&mut self) {
        self.paused = true;
        let _ = sys::ioctl_int(self.fd.as_raw_fd(), DROP_MASTER, 0);
    }

    /// Back on our VT: master again, modes set anew, everything redrawn.
    pub fn resume(&mut self, d: &mut Desk) {
        if let Err(e) = sys::ioctl_int(self.fd.as_raw_fd(), SET_MASTER, 0) {
            eprintln!("drm: cannot become master again: {e}");
        }
        self.paused = false;
        for m in &mut self.mons {
            m.set = false;
            m.flip_pending = false;
            m.gen += 1;
            m.vblank_pending = false;
            m.shown = None;
            m.pending_scan = None;
            m.scanning = false;
            if let Some(c) = m.cursor.as_mut() {
                c.on = false;
                c.img.clear();
            }
            for b in &mut m.bufs {
                b.missed.add(ALL);
            }
        }
        // Another session may have changed them.
        for i in 0..self.mons.len() {
            if self.mons[i].role != Role::Off {
                let (deep, vrr) = (self.mons[i].deep, self.mons[i].vrr);
                if deep {
                    self.set_hdr_props(i, true);
                }
                if vrr {
                    self.set_vrr(i, true);
                }
            }
        }
        for o in d.outputs.iter_mut() {
            o.frame_pending = false;
        }
        d.damage_all();
    }

    /// The frame last drawn for monitor `mi` (output `oi`), the pointer in it as shown.
    pub fn pixels(&self, d: &mut Desk, oi: usize, mi: usize) -> Option<(Vec<u32>, i32, i32)> {
        let m = &self.mons[mi];
        let (w, h) = m.dims();
        let mut px = if m.last_direct {
            // The GPU's monitor buffers have it (turned, maybe PQ): the frame it was made from.
            let out = d.outputs[oi].id;
            let (px, fw, fh) = d.gpu.as_mut()?.frame_peek(out).ok()?;
            if (fw, fh) != (w, h) {
                return None;
            }
            px
        } else {
            if m.shadow.len() != (w * h) as usize {
                return None;
            }
            m.shadow.clone()
        };
        if d.outputs[oi].hw_cursor && !crate::snip::hides_cursor(d) {
            self.blend_cursor(mi, &mut px, w, h);
        }
        Some((px, w, h))
    }
}

unsafe fn libc_read(fd: RawFd, buf: &mut [u8]) -> isize {
    extern "C" {
        fn read(fd: i32, buf: *mut std::ffi::c_void, n: usize) -> isize;
    }
    read(fd, buf.as_mut_ptr() as *mut std::ffi::c_void, buf.len())
}

fn get_connector(raw: RawFd, id: u32) -> Option<(GetConnector, Vec<ModeInfo>, Vec<u32>)> {
    for _ in 0..4 {
        let mut c = GetConnector { connector_id: id, ..Default::default() };
        unsafe { ioctl_ptr(raw, GETCONNECTOR, &mut c).ok()? };
        let mut modes = vec![zero_mode(); c.count_modes as usize];
        let mut encs = vec![0u32; c.count_encoders as usize];
        let mut props = vec![0u32; c.count_props as usize];
        let mut vals = vec![0u64; c.count_props as usize];
        let (nm, ne, np) = (c.count_modes, c.count_encoders, c.count_props);
        let mut c2 = GetConnector {
            connector_id: id,
            modes_ptr: modes.as_mut_ptr() as u64,
            encoders_ptr: encs.as_mut_ptr() as u64,
            props_ptr: props.as_mut_ptr() as u64,
            prop_values_ptr: vals.as_mut_ptr() as u64,
            count_modes: nm,
            count_encoders: ne,
            count_props: np,
            ..Default::default()
        };
        unsafe { ioctl_ptr(raw, GETCONNECTOR, &mut c2).ok()? };
        // A monitor plugged in between the two calls: ask again.
        if c2.count_modes > nm || c2.count_encoders > ne || c2.count_props > np {
            continue;
        }
        modes.truncate(c2.count_modes as usize);
        encs.truncate(c2.count_encoders as usize);
        return Some((c2, modes, encs));
    }
    None
}

impl Drop for Drm {
    fn drop(&mut self) {
        let raw = self.fd.as_raw_fd();
        for i in 0..self.mons.len() {
            if self.mons[i].deep || self.mons[i].hdr_blob != 0 {
                self.set_hdr_props(i, false);
            }
            if self.mons[i].vrr {
                self.set_vrr(i, false);
            }
        }
        for m in std::mem::take(&mut self.mons) {
            // What was on the CRTC before us (the console's framebuffer), if anything was.
            if m.saved.fb_id != 0 {
                let mut conn = m.conn;
                let mut req = m.saved;
                req.set_connectors_ptr = &mut conn as *mut u32 as u64;
                req.count_connectors = 1;
                let _ = unsafe { ioctl_ptr(raw, SETCRTC, &mut req) };
            }
            self.free(m);
        }
        let _ = sys::ioctl_int(raw, DROP_MASTER, 0);
    }
}

/// Monitor `m` as a desk output, everything damaged: its id.
pub fn add_output(d: &mut Desk, m: &Monitor, card: &str) -> u32 {
    let (w, h) = m.dims();
    let mm = if m.rot % 180 == 90 { m.mm.map(|(a, b)| (b, a)) } else { m.mm };
    let spec = super::OutSpec { w, h, scale: 1.0, mm, pos_mm: None, hz: None };
    let idx = d.add_output(m.name.clone(), w, h, &spec, m.refresh_mhz);
    let r = d.outputs[idx].rect();
    d.outputs[idx].damage.add(r);
    eprintln!(
        "kms: {} {}x{} @ {:.2} Hz{} on {card}",
        m.name,
        m.w,
        m.h,
        m.refresh_mhz as f64 / 1000.0,
        m.mm.map_or(String::new(), |(w, h)| format!(", {w}x{h} mm")),
    );
    d.outputs[idx].id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanout_ioctl_structs_are_the_kernels_layout() {
        use super::*;
        assert_eq!(std::mem::size_of::<FbCmd2>(), 104);
        assert_eq!(std::mem::size_of::<CursorCmd>(), 28);
        assert_eq!(std::mem::size_of::<PrimeHandle>(), 12);
        assert_eq!(std::mem::offset_of!(FbCmd2, modifier), 72);
    }

    #[test]
    fn hdr_is_read_from_the_edid() {
        // A base block and a CTA-861 extension: a video block, then HDR static metadata.
        let mut edid = vec![0u8; 256];
        let ext = &mut edid[128..];
        ext[0] = 0x02;
        ext[1] = 3;
        // Video data block (tag 2, 2 bytes), HDR static metadata (tag 7, ext tag 6).
        ext[4..7].copy_from_slice(&[2 << 5 | 2, 16, 4]);
        ext[7..11].copy_from_slice(&[7 << 5 | 3, 6, 0b0000_0101, 1]);
        ext[2] = 11;
        assert!(edid_takes_pq(&edid));
        // SDR and HLG only: no PQ.
        edid[128 + 9] = 0b0000_1001;
        assert!(!edid_takes_pq(&edid));
        // No extension at all.
        assert!(!edid_takes_pq(&edid[..128]));
    }

    #[test]
    fn hdr_metadata_is_the_kernels_layout() {
        let md = HdrMetadata { eotf: 2, max_cll: 203, ..Default::default() };
        let b: &[u8] = unsafe { std::slice::from_raw_parts(&md as *const HdrMetadata as *const u8, 32) };
        assert_eq!(b[4], 2, "eotf right after the u32 type");
        assert_eq!(u16::from_ne_bytes([b[26], b[27]]), 203, "max_cll at offset 26");
    }
}
