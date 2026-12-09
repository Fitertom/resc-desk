//! Screen-share frames made by the GPU (capture.rs): a frame already drawn — a monitor's last
//! frame of ours, or the game's own buffer that went to it straight — blitted into the
//! stream's buffer, on the queue after the frame, nothing waited for.
//!
//! - Into a dma-buf of the stream's (xdg-desktop-portal-wlr allocates one when PipeWire's
//!   consumer takes them): the blit and nothing else, the CPU never sees a pixel.
//! - Into shared memory: blitted into a scratch image, copied into a mapped buffer of ours;
//!   capture.rs copies that into the client's memory on a thread of its own.
//!
//! Each grab has a command buffer and fence of its own (a slot); `grab_poll` says which are
//! done. The next frame on the monitor waits for the blit by its first barrier (from the
//! transfer stage), so a frame of ours never overwrites what is being read.
use super::*;

/// Where a part of the picture comes from.
pub enum GrabSrc {
    /// The output's last frame of ours (by output id).
    Output(u32),
    /// A client's buffer as it went to the monitor (a game, scanned out).
    Buffer(Rc<crate::shm::Buffer>),
}

/// One part: `from` (its own px) into `to` (the stream buffer's px), scaled if they differ.
pub struct GrabPart {
    pub src: GrabSrc,
    pub from: Rect,
    pub to: Rect,
}

/// Where the picture goes.
pub enum GrabDst {
    Dmabuf(Rc<crate::shm::Buffer>),
    /// Our mapped memory, w×h tightly packed (`grab_poll` gives it).
    Host,
}

struct Slot {
    cmd: H,
    fence: H,
    /// In flight (or done and its memory not yet given back: `grab_free`).
    busy: bool,
    done: bool,
    /// Into our memory (shared-memory stream), not a dma-buf.
    to_host: bool,
    ticket: u64,
    host: Option<(Buffer, u64)>,
    scratch: Option<(Image, i32, i32)>,
    /// The client buffers read or written, kept till done.
    holds: Vec<Rc<crate::shm::Buffer>>,
}

/// A client buffer imported for grabs: the image, and a semaphore for its render fence.
struct Imp {
    buf: Weak<crate::shm::Buffer>,
    img: Image,
    sem: H,
}

#[derive(Default)]
pub(super) struct Grabs {
    slots: Vec<Slot>,
    next: u64,
    dst: HashMap<usize, Imp>,
    src: HashMap<usize, Imp>,
    /// What a stream's dma-buf may be (format, modifiers), and what a game's may be read from.
    pub(super) dst_formats: Vec<(u32, Vec<u64>)>,
    pub(super) src_formats: Vec<(u32, u64)>,
}

/// The single-plane modifiers of the 8-bit formats that take `use_` with `features`, as
/// dma-buf images.
pub(super) unsafe fn probe(i: &Instance, pd: H, use_: u32, features: u32) -> Vec<(u32, u64)> {
    let mut out = Vec::new();
    for drm in crate::dmabuf::FORMATS {
        let vf = vk_format(drm);
        let mut list = DrmModifierList { s_type: sx::DRM_FORMAT_MODIFIER_PROPERTIES_LIST, p_next: std::ptr::null_mut(), count: 0, props: std::ptr::null_mut() };
        let mut fp = FormatProperties2 { s_type: sx::FORMAT_PROPERTIES_2, p_next: &mut list as *mut _ as *mut c_void, linear: 0, optimal: 0, buffer: 0 };
        (i.vkGetPhysicalDeviceFormatProperties2)(pd, vf, &mut fp);
        let mut mods = vec![DrmModifierProps::default(); list.count as usize];
        list.props = mods.as_mut_ptr();
        (i.vkGetPhysicalDeviceFormatProperties2)(pd, vf, &mut fp);
        mods.truncate(list.count as usize);
        for m in mods {
            if m.plane_count != 1 || m.features & features != features {
                continue;
            }
            let mi = ImageDrmModifierInfo { s_type: sx::PHYSICAL_DEVICE_IMAGE_DRM_FORMAT_MODIFIER_INFO, p_next: std::ptr::null(), modifier: m.modifier, sharing: 0, qf_count: 0, qfs: std::ptr::null() };
            let ei = ExternalImageFormatInfo { s_type: sx::PHYSICAL_DEVICE_EXTERNAL_IMAGE_FORMAT_INFO, p_next: &mi as *const _ as P, handle_type: HANDLE_DMA_BUF };
            let info = ImageFormatInfo2 { s_type: sx::PHYSICAL_DEVICE_IMAGE_FORMAT_INFO_2, p_next: &ei as *const _ as P, format: vf, image_type: IMAGE_TYPE_2D, tiling: TILING_DRM_FORMAT_MODIFIER, usage: use_, flags: 0 };
            let mut ep = ExternalImageFormatProperties { s_type: sx::EXTERNAL_IMAGE_FORMAT_PROPERTIES, p_next: std::ptr::null_mut(), features: 0, export_from: 0, compatible: 0 };
            let mut ip = ImageFormatProperties2 { s_type: sx::IMAGE_FORMAT_PROPERTIES_2, p_next: &mut ep as *mut _ as *mut c_void, props: [0; 4] };
            if (i.vkGetPhysicalDeviceImageFormatProperties2)(pd, &info, &mut ip) == SUCCESS && ep.features & EXTERNAL_MEMORY_IMPORTABLE != 0 {
                out.push((drm, m.modifier));
            }
        }
    }
    out
}

/// What a stream's dma-buf may be, grouped by format: only those with no alpha (our frames'
/// alpha is no picture's, a consumer must not see it).
pub(super) fn group(v: &[(u32, u64)]) -> Vec<(u32, Vec<u64>)> {
    let mut out: Vec<(u32, Vec<u64>)> = Vec::new();
    for &(f, m) in v.iter().filter(|(f, _)| !crate::dmabuf::has_alpha(*f)) {
        match out.iter_mut().find(|(g, _)| *g == f) {
            Some((_, ms)) => ms.push(m),
            None => out.push((f, vec![m])),
        }
    }
    out
}

impl Gpu {
    /// The stream's dma-buf formats (format, modifiers), and the GPU's dev_t; None: shared
    /// memory only.
    pub fn grab_dmabuf(&self) -> Option<(u64, &[(u32, Vec<u64>)])> {
        if self.grabs.dst_formats.is_empty() {
            return None;
        }
        Some((self.drm_dev?, &self.grabs.dst_formats))
    }

    /// Whether a game's buffer `b` can be read for a stream.
    pub fn grab_can_read(&self, b: &crate::shm::Buffer) -> bool {
        b.dmabuf.as_ref().is_some_and(|dm| self.grabs.src_formats.contains(&(dm.format, dm.modifier)) && !dm.y_invert)
    }

    /// Starts `parts` into `dst` (w×h); a ticket for `grab_poll`.
    pub fn grab(&mut self, dst: &GrabDst, w: i32, h: i32, parts: &[GrabPart]) -> R<u64> {
        unsafe { self.grab_inner(dst, w, h, parts) }
    }

    unsafe fn grab_inner(&mut self, dst: &GrabDst, w: i32, h: i32, parts: &[GrabPart]) -> R<u64> {
        let null = std::ptr::null();
        self.grab_gc();
        // A free slot, or a new one.
        let si = match self.grabs.slots.iter().position(|s| !s.busy) {
            Some(i) => i,
            None => {
                if self.grabs.slots.len() >= 6 {
                    return Err("too many grabs in flight".into());
                }
                let cai = CommandBufferAllocateInfo { s_type: st::COMMAND_BUFFER_ALLOCATE_INFO, p_next: null, pool: self.pool, level: 0, count: 1 };
                let mut cmd = 0;
                check((self.f.vkAllocateCommandBuffers)(self.dev, &cai, &mut cmd), "vkAllocateCommandBuffers (grab)")?;
                let fci = FenceCreateInfo { s_type: st::FENCE_CREATE_INFO, p_next: null, flags: 0 };
                let mut fence = 0;
                check((self.f.vkCreateFence)(self.dev, &fci, null, &mut fence), "vkCreateFence (grab)")?;
                self.grabs.slots.push(Slot { cmd, fence, busy: false, done: false, to_host: false, ticket: 0, host: None, scratch: None, holds: Vec::new() });
                self.grabs.slots.len() - 1
            }
        };
        // Where the blits go: the stream's dma-buf, or our scratch image.
        let (dimg, dbuf) = match dst {
            GrabDst::Dmabuf(b) => {
                let dm = b.dmabuf.as_ref().ok_or("not a dma-buf")?;
                if dm.w != w || dm.h != h {
                    return Err("wrong size".into());
                }
                (self.grab_import(b, true)?.0, Some(b.clone()))
            }
            GrabDst::Host => {
                let slot = &self.grabs.slots[si];
                if slot.scratch.as_ref().map_or(true, |s| (s.1, s.2) != (w, h)) {
                    if let Some((img, ..)) = self.grabs.slots[si].scratch.take() {
                        self.free_image(&img);
                    }
                    let img = self.image(w, h, 1, usage::TRANSFER_DST | usage::TRANSFER_SRC)?;
                    self.grabs.slots[si].scratch = Some((img, w, h));
                }
                let size = w as u64 * h as u64 * 4;
                if self.grabs.slots[si].host.as_ref().map_or(true, |(_, s)| *s != size) {
                    if let Some((b, _)) = self.grabs.slots[si].host.take() {
                        self.free_buffer(&b);
                    }
                    let b = self.buffer(size, usage::TRANSFER_DST)?;
                    self.grabs.slots[si].host = Some((b, size));
                }
                (self.grabs.slots[si].scratch.as_ref().unwrap().0.img, None)
            }
        };
        // The sources: images, their layouts now, and render fences to wait for.
        struct Src {
            img: H,
            foreign: bool,
            from: Rect,
            to: Rect,
        }
        let mut srcs = Vec::new();
        let mut waits = Vec::new();
        let mut holds: Vec<Rc<crate::shm::Buffer>> = dbuf.into_iter().collect();
        for p in parts {
            match &p.src {
                GrabSrc::Output(id) => {
                    let Some(o) = self.outs.iter().find(|o| o.id == *id) else { continue };
                    if o.fresh {
                        continue;
                    }
                    srcs.push(Src { img: o.target.img, foreign: false, from: p.from, to: p.to });
                }
                GrabSrc::Buffer(b) => {
                    let (img, sem) = self.grab_import(b, false)?;
                    if sem != 0 {
                        waits.push(sem);
                    }
                    holds.push(b.clone());
                    srcs.push(Src { img, foreign: true, from: p.from, to: p.to });
                }
            }
        }
        let (f, cmd) = (&self.f, self.grabs.slots[si].cmd);
        let bar = |img: H, src: (u32, u32, u32, u32), dst: (u32, u32, u32, u32)| {
            let mut b = ImageMemoryBarrier::new(img, SubresourceRange::color(0, 1), src.1, dst.1, src.2, dst.2);
            b.src_qf = src.3;
            b.dst_qf = dst.3;
            (f.vkCmdPipelineBarrier)(cmd, src.0, dst.0, 0, 0, std::ptr::null(), 0, std::ptr::null(), 1, &b);
        };
        let fam = self.family;
        const IGN: u32 = QUEUE_FAMILY_IGNORED;
        (f.vkResetCommandBuffer)(cmd, 0);
        let bi = CommandBufferBeginInfo { s_type: st::COMMAND_BUFFER_BEGIN_INFO, p_next: null, flags: ONE_TIME_SUBMIT, inheritance: null };
        check((f.vkBeginCommandBuffer)(cmd, &bi), "vkBeginCommandBuffer (grab)")?;
        let foreign_dst = matches!(dst, GrabDst::Dmabuf(_));
        // The destination: what was in it does not matter.
        if foreign_dst {
            bar(dimg, (stage::TOP, access::NONE, layout::UNDEFINED, QUEUE_FAMILY_FOREIGN), (stage::TRANSFER, access::TRANSFER_WRITE, layout::TRANSFER_DST, fam));
        } else {
            bar(dimg, (stage::TOP, access::NONE, layout::UNDEFINED, IGN), (stage::TRANSFER, access::TRANSFER_WRITE, layout::TRANSFER_DST, IGN));
        }
        // Black where no part goes («Все мониторы» round the monitors).
        let full = Rect::new(0, 0, w, h);
        let covered: i64 = srcs.iter().map(|s| s.to.intersect(&full)).map(|r| r.w as i64 * r.h as i64).sum();
        if covered < w as i64 * h as i64 {
            let black = [0.0f32, 0.0, 0.0, 1.0];
            let range = SubresourceRange::color(0, 1);
            (f.vkCmdClearColorImage)(cmd, dimg, layout::TRANSFER_DST, &black, 1, &range);
            bar(dimg, (stage::TRANSFER, access::TRANSFER_WRITE, layout::TRANSFER_DST, IGN), (stage::TRANSFER, access::TRANSFER_WRITE, layout::TRANSFER_DST, IGN));
        }
        for s in &srcs {
            if s.foreign {
                bar(s.img, (stage::TOP, access::NONE, layout::GENERAL, QUEUE_FAMILY_FOREIGN), (stage::TRANSFER, access::TRANSFER_READ, layout::TRANSFER_SRC, fam));
            }
            let blit = ImageBlit {
                src_sub: SubresourceLayers::color(0),
                src: [[s.from.x, s.from.y, 0], [s.from.x1(), s.from.y1(), 1]],
                dst_sub: SubresourceLayers::color(0),
                dst: [[s.to.x, s.to.y, 0], [s.to.x1(), s.to.y1(), 1]],
            };
            let scaled = s.from.w != s.to.w || s.from.h != s.to.h;
            (f.vkCmdBlitImage)(cmd, s.img, layout::TRANSFER_SRC, dimg, layout::TRANSFER_DST, 1, &blit, if scaled { FILTER_LINEAR } else { FILTER_NEAREST });
            if s.foreign {
                bar(s.img, (stage::TRANSFER, access::NONE, layout::TRANSFER_SRC, fam), (stage::BOTTOM, access::NONE, layout::GENERAL, QUEUE_FAMILY_FOREIGN));
            }
        }
        match dst {
            GrabDst::Dmabuf(_) => {
                bar(dimg, (stage::TRANSFER, access::TRANSFER_WRITE, layout::TRANSFER_DST, fam), (stage::BOTTOM, access::NONE, layout::GENERAL, QUEUE_FAMILY_FOREIGN));
            }
            GrabDst::Host => {
                bar(dimg, (stage::TRANSFER, access::TRANSFER_WRITE, layout::TRANSFER_DST, IGN), (stage::TRANSFER, access::TRANSFER_READ, layout::TRANSFER_SRC, IGN));
                let rb = self.grabs.slots[si].host.as_ref().unwrap().0.buf;
                let c = BufferImageCopy { buffer_offset: 0, row_length: w as u32, image_height: h as u32, sub: SubresourceLayers::color(0), offset: [0, 0, 0], extent: [w as u32, h as u32, 1] };
                (f.vkCmdCopyImageToBuffer)(cmd, dimg, layout::TRANSFER_SRC, rb, 1, &c);
                let mb = MemoryBarrier { s_type: st::MEMORY_BARRIER, p_next: null, src_access: access::TRANSFER_WRITE, dst_access: access::HOST_READ };
                (f.vkCmdPipelineBarrier)(cmd, stage::TRANSFER, stage::HOST, 0, 1, &mb, 0, std::ptr::null(), 0, std::ptr::null());
            }
        }
        check((f.vkEndCommandBuffer)(cmd), "vkEndCommandBuffer (grab)")?;
        let stages = vec![stage::TRANSFER; waits.len()];
        let si_ = SubmitInfo {
            s_type: st::SUBMIT_INFO,
            p_next: null,
            wait_count: waits.len() as u32,
            wait_sems: waits.as_ptr(),
            wait_stages: stages.as_ptr(),
            cmd_count: 1,
            cmds: &cmd,
            signal_count: 0,
            signal_sems: std::ptr::null(),
        };
        check((f.vkQueueSubmit)(self.queue, 1, &si_, self.grabs.slots[si].fence), "vkQueueSubmit (grab)")?;
        self.grabs.next += 1;
        let t = self.grabs.next;
        let s = &mut self.grabs.slots[si];
        s.busy = true;
        s.done = false;
        s.to_host = !foreign_dst;
        s.ticket = t;
        s.holds = holds;
        Ok(t)
    }

    /// The grabs done since last asked: (ticket, our memory with the picture for a shared-
    /// memory grab: given back by `grab_free`). A dma-buf grab's slot is free at once.
    pub fn grab_poll(&mut self) -> Vec<(u64, Option<*const u8>)> {
        let mut out = Vec::new();
        for s in &mut self.grabs.slots {
            if !s.busy || s.done {
                continue;
            }
            if unsafe { (self.f.vkGetFenceStatus)(self.dev, s.fence) } != SUCCESS {
                continue;
            }
            unsafe { (self.f.vkResetFences)(self.dev, 1, &s.fence) };
            s.holds.clear();
            match &s.host {
                Some((b, _)) if s.to_host => {
                    s.done = true;
                    out.push((s.ticket, Some(b.ptr as *const u8)));
                }
                _ => {
                    s.busy = false;
                    out.push((s.ticket, None));
                }
            }
        }
        out
    }

    /// A shared-memory grab's memory is read: the slot is free.
    pub fn grab_free(&mut self, ticket: u64) {
        if let Some(s) = self.grabs.slots.iter_mut().find(|s| s.busy && s.ticket == ticket) {
            s.busy = false;
            s.done = false;
        }
    }

    /// A client buffer as an image to blit into (`dst`) or from, imported once; and from, the
    /// semaphore its render fence is in now (0: none).
    unsafe fn grab_import(&mut self, b: &Rc<crate::shm::Buffer>, dst: bool) -> R<(H, H)> {
        let dm = b.dmabuf.as_ref().ok_or("not a dma-buf")?;
        let key = Rc::as_ptr(b) as usize;
        let have = {
            let m = if dst { &self.grabs.dst } else { &self.grabs.src };
            m.get(&key).is_some_and(|i| i.buf.strong_count() > 0 && std::ptr::eq(i.buf.as_ptr(), Rc::as_ptr(b)))
        };
        if !have {
            let old = if dst { self.grabs.dst.remove(&key) } else { self.grabs.src.remove(&key) };
            if let Some(i) = old {
                self.free_imp(&i);
            }
            let img = self.import_image(dm, if dst { usage::TRANSFER_DST } else { usage::TRANSFER_SRC })?;
            let imp = Imp { buf: Rc::downgrade(b), img, sem: 0 };
            if dst {
                self.grabs.dst.insert(key, imp);
            } else {
                self.grabs.src.insert(key, imp);
            }
        }
        let img = if dst { self.grabs.dst[&key].img.img } else { self.grabs.src[&key].img.img };
        if dst {
            return Ok((img, 0));
        }
        // The game's rendering into it, waited for on our queue.
        let mut sem = 0;
        if let (Some(sf), Some(fence)) = (self.sem_fns.as_ref(), dm.read_fence()) {
            let imp = self.grabs.src.get_mut(&key).unwrap();
            if imp.sem == 0 {
                let ci = SemaphoreCreateInfo { s_type: sx::SEMAPHORE_CREATE_INFO, p_next: std::ptr::null(), flags: 0 };
                (self.f.vkCreateSemaphore)(self.dev, &ci, std::ptr::null(), &mut imp.sem);
            }
            if imp.sem != 0 {
                let fd = fence.into_raw_fd();
                let info = ImportSemaphoreFdInfo { s_type: sx::IMPORT_SEMAPHORE_FD_INFO, p_next: std::ptr::null(), semaphore: imp.sem, flags: SEMAPHORE_IMPORT_TEMPORARY, handle_type: SEMAPHORE_HANDLE_SYNC_FD, fd };
                if (sf.vkImportSemaphoreFdKHR)(self.dev, &info) == SUCCESS {
                    sem = imp.sem;
                } else {
                    drop(OwnedFd::from_raw_fd(fd));
                }
            }
        }
        Ok((img, sem))
    }

    unsafe fn free_imp(&self, i: &Imp) {
        self.free_image(&i.img);
        if i.sem != 0 {
            (self.f.vkDestroySemaphore)(self.dev, i.sem, std::ptr::null());
        }
    }

    /// Imports whose buffers are gone (none of them in flight: slots hold theirs).
    unsafe fn grab_gc(&mut self) {
        for dst in [true, false] {
            let m = if dst { &mut self.grabs.dst } else { &mut self.grabs.src };
            let gone: Vec<usize> = m.iter().filter(|(_, i)| i.buf.strong_count() == 0).map(|(k, _)| *k).collect();
            let gone: Vec<Imp> = gone.into_iter().filter_map(|k| m.remove(&k)).collect();
            for i in gone {
                self.free_imp(&i);
            }
        }
    }

    /// Everything of the grabs, at the end (the device idle).
    pub(super) unsafe fn grab_drop(&mut self) {
        let null = std::ptr::null();
        for s in std::mem::take(&mut self.grabs.slots) {
            (self.f.vkDestroyFence)(self.dev, s.fence, null);
            if let Some((b, _)) = s.host {
                self.free_buffer(&b);
            }
            if let Some((img, ..)) = s.scratch {
                self.free_image(&img);
            }
        }
        for i in std::mem::take(&mut self.grabs.dst).into_values().chain(std::mem::take(&mut self.grabs.src).into_values()) {
            self.free_imp(&i);
        }
    }
}
