//! A magnifier has a private exclusion list. It can see behind Smooth without
//! hiding Smooth from other capture clients. Inspired by 123gg456atonix/smooth.
use super::*;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use windows::System::{DispatcherQueue, DispatcherQueueHandler};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Gdi::HRGN;
use windows::Win32::UI::Magnification::*;

#[derive(Default)]
struct Patch {
    rect: RECT,
    pixels: Vec<u8>,
    changed: bool,
}

#[derive(Default)]
struct Batch {
    patches: Vec<Patch>,
    exclude: Vec<isize>,
    interval: Duration,
}

pub(super) struct Worker {
    pub(super) thread: Rc<std::thread::JoinHandle<()>>,
    request: SyncSender<Batch>,
    ready: Receiver<Batch>,
    textures: RefCell<Vec<ID2D1Bitmap1>>,
}

fn size(r: RECT) -> (u32, u32) {
    ((r.right - r.left) as u32, (r.bottom - r.top) as u32)
}

fn contains(outer: RECT, r: RECT) -> bool {
    r.left >= outer.left && r.top >= outer.top && r.right <= outer.right && r.bottom <= outer.bottom
}

// Merge adjacent islands, but never span the gap between a top notch and a bottom bar.
fn add_area(areas: &mut Vec<RECT>, area: RECT) {
    for old in areas.iter_mut() {
        let union = RECT { left: old.left.min(area.left), top: old.top.min(area.top), right: old.right.max(area.right), bottom: old.bottom.max(area.bottom) };
        let pixels = |r| {
            let (w, h) = size(r);
            u64::from(w) * u64::from(h)
        };
        if pixels(union) <= (pixels(*old) + pixels(area)) * 5 / 4 {
            *old = union;
            return;
        }
    }
    areas.push(area);
}

fn pump() {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

impl Worker {
    pub(super) fn start(show: isize) -> Result<Self> {
        let queue = DispatcherQueue::GetForCurrentThread()?;
        let (request, work) = sync_channel::<Batch>(1);
        let (post, ready) = sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("glass-background".into())
            .spawn(move || {
                let wake = DispatcherQueueHandler::new(move || {
                    let cap = SCREENS.with(|screens| screens.borrow().get(&show).and_then(Weak::upgrade));
                    if let Some(cap) = cap {
                        if let Source::Filtered(worker) = &cap.source {
                            if let Err(e) = worker.update(&cap) {
                                eprintln!("Glass recording: {e:?}");
                                cap.failed.set(true);
                            }
                        }
                    }
                    Ok(())
                });
                let mut batch = Batch::default();
                let mut lenses = Vec::new();
                let mut due = Instant::now();
                let mut idle = 0;
                let init = unsafe { MagInitialize().as_bool() };
                if init {
                    'capture: while post.send(batch).is_ok() && queue.TryEnqueue(&wake).unwrap_or(false) {
                        // Magnifier owns windows. Keep servicing synchronous messages during modal moves.
                        batch = loop {
                            pump();
                            match work.recv_timeout(Duration::from_millis(16)) {
                                Ok(next) => break next,
                                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break 'capture,
                                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                            }
                        };
                        std::thread::park_timeout(due.saturating_duration_since(Instant::now()));
                        pump();
                        let start = Instant::now();
                        if let Err(e) = sample(&mut lenses, &mut batch) {
                            eprintln!("Glass sampling: {e:?}");
                            break;
                        }
                        idle = if batch.patches.iter().any(|p| p.changed) { 0 } else { (idle + 1).min(5) };
                        due = start + if idle == 5 { Duration::from_millis(80) } else { batch.interval };
                    }
                    drop(lenses);
                    unsafe {
                        let _ = MagUninitialize();
                    }
                }
                drop(post);
                let _ = queue.TryEnqueue(&wake);
            })
            .map_err(|err| Error::new(E_FAIL, err.to_string()))?;
        Ok(Self { thread: Rc::new(thread), request, ready, textures: RefCell::new(Vec::new()) })
    }

    fn update(&self, cap: &Capture) -> Result<()> {
        let mut batch = match self.ready.try_recv() {
            Ok(b) => b,
            Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(()),
            Err(_) => return Err(Error::new(E_FAIL, "Background capture stopped")),
        };
        let exclude = SCREENS.with(|screens| {
            let mut list = Vec::new();
            for c in screens.borrow().values().filter_map(Weak::upgrade) {
                list.push(c.show);
                list.extend(c.settings.get());
                c.module_exclusions(&mut list);
            }
            list
        });
        let mut panes = cap.panes.borrow_mut();
        panes.retain(|p| p.strong_count() > 0);
        let mut areas = Vec::new();
        let mut textures = self.textures.borrow_mut();
        textures.truncate(batch.patches.len());
        let mut painted = false;
        if batch.exclude == exclude {
            for (i, p) in batch.patches.iter().enumerate() {
                let (width, height) = size(p.rect);
                let dims = D2D_SIZE_U { width, height };
                unsafe {
                    if textures.get(i).is_some_and(|t| t.GetPixelSize() != dims) {
                        textures.truncate(i);
                    }
                    if i == textures.len() {
                        let props = D2D1_BITMAP_PROPERTIES1 {
                            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                            dpiX: 96.,
                            dpiY: 96.,
                            ..Default::default()
                        };
                        textures.push(cap.dc.CreateBitmap(dims, Some(p.pixels.as_ptr().cast()), width * 4, &props)?);
                    } else if p.changed {
                        textures[i].CopyFromMemory(None, p.pixels.as_ptr().cast(), width * 4)?;
                    }
                }
            }
        }
        for pane in panes.iter().filter_map(Weak::upgrade) {
            let Some(mut shape) = pane.position(cap) else { continue };
            let r = shape.rect;
            let pad = (3. * pane.blur).ceil() as i32 + 2;
            let x = cap.origin.0 + r.x.round() as i32;
            let y = cap.origin.1 + r.y.round() as i32;
            let area = RECT { left: x - pad, top: y - pad, right: x + r.w.ceil() as i32 + pad, bottom: y + r.h.ceil() as i32 + pad };
            add_area(&mut areas, area);
            // While dragging, draw the area requested on the previous frame.
            let Some(area) = pane.requested.replace(Some(area)).filter(|old| size(*old) == size(area)) else { continue };
            if batch.exclude != exclude {
                continue;
            }
            if let Some((i, p)) = batch.patches.iter().enumerate().find(|(_, p)| contains(p.rect, area)) {
                shape.rect.x = (area.left + pad - p.rect.left) as f32;
                shape.rect.y = (area.top + pad - p.rect.top) as f32;
                let key = (p.rect, shape);
                if p.changed || pane.last_patch.get() != Some(key) {
                    pane.draw(cap, &textures[i], shape)?;
                    pane.last_patch.set(Some(key));
                    painted = true;
                }
            }
        }
        if painted {
            cap.presented();
        }
        cap.last.set(Instant::now());
        batch.patches.resize_with(areas.len(), Patch::default);
        for (patch, area) in batch.patches.iter_mut().zip(areas) {
            patch.rect = area;
        }
        // A popup changes both the exclusion list and the background areas. Sample the new set immediately.
        if batch.exclude != exclude {
            self.thread.thread().unpark();
        }
        batch.exclude = exclude;
        batch.interval = cap.period.get();
        self.request.try_send(batch).map_err(|_| Error::new(E_FAIL, "Background request rejected"))
    }
}

// The callback runs synchronously on the magnifier's thread. Ignore unsolicited
// updates and late callbacks for an old size.
thread_local! {
    static READ: RefCell<Option<Patch>> = const { RefCell::new(None) };
}

fn layout(header: MAGIMAGEHEADER) -> Option<(usize, usize, usize)> {
    let row = (header.width as usize).checked_mul(4)?;
    let stride = header.stride as usize;
    let offset = header.offset as usize;
    let rows = header.height as usize;
    let end = offset.checked_add(stride.checked_mul(rows.checked_sub(1)?)?)?.checked_add(row)?;
    (row > 0 && stride >= row && end <= header.cbSize && end <= isize::MAX as usize).then_some((row, stride, offset))
}

unsafe extern "system" fn receive(_: HWND, data: *mut std::ffi::c_void, header: MAGIMAGEHEADER, _: *mut std::ffi::c_void, _: MAGIMAGEHEADER, _: RECT, _: RECT, _: HRGN) -> BOOL {
    READ.with_borrow_mut(|pending| {
        let Some(Patch { rect, pixels, .. }) = pending else { return };
        if data.is_null() || (header.width, header.height) != size(*rect) {
            return;
        }
        let Some((row, stride, offset)) = layout(header) else { return };
        pixels.clear();
        // Magnifier provides Windows screen pixels in BGRA order.
        if row == stride {
            let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>().add(offset), row * header.height as usize) };
            pixels.extend_from_slice(bytes);
            return;
        }
        for y in 0..header.height as usize {
            let src = unsafe { std::slice::from_raw_parts(data.cast::<u8>().add(offset + y * stride), row) };
            pixels.extend_from_slice(src);
        }
    });
    BOOL(1)
}

struct Lens {
    host: HWND,
    mag: HWND,
    rect: RECT,
    exclude: Vec<isize>,
    spare: Vec<u8>,
}

impl Lens {
    fn new() -> Result<Self> {
        unsafe {
            let host = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, w!("Static"), None, WS_POPUP, 0, 0, 1, 1, None, None, None, None)?;
            let mut lens = Self { host, mag: HWND::default(), rect: RECT::default(), exclude: Vec::new(), spare: Vec::new() };
            lens.mag = CreateWindowExW(WINDOW_EX_STYLE(0), WC_MAGNIFIER, None, WS_CHILD | WS_VISIBLE, 0, 0, 1, 1, Some(host), None, None, None)?;
            MagSetImageScalingCallback(lens.mag, Some(receive)).ok()?;
            Ok(lens)
        }
    }

    fn grab(&mut self, patch: &mut Patch, exclude: &[isize]) -> Result<()> {
        let (w, h) = size(patch.rect);
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 16_777_216 {
            return Err(Error::new(E_FAIL, "Invalid capture area"));
        }
        let moved = self.rect != patch.rect || self.exclude != exclude;
        unsafe {
            if size(self.rect) != (w, h) {
                for hwnd in [self.host, self.mag] {
                    SetWindowPos(hwnd, None, 0, 0, w as i32, h as i32, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW)?;
                }
            }
            if self.exclude != exclude {
                let mut list = vec![self.host];
                list.extend(exclude.iter().map(|h| HWND(*h as _)));
                MagSetWindowFilterList(self.mag, MW_FILTERMODE_EXCLUDE, list.len() as i32, list.as_mut_ptr()).ok()?;
                self.exclude = exclude.to_vec();
            }
            // The first sample after moving can still show the previous source.
            if moved {
                let _ = MagSetWindowSource(self.mag, patch.rect);
            }
            self.spare.clear();
            READ.set(Some(Patch { rect: patch.rect, pixels: std::mem::take(&mut self.spare), changed: false }));
            let ok = MagSetWindowSource(self.mag, patch.rect);
            self.spare = READ.take().ok_or_else(Error::empty)?.pixels;
            ok.ok()?;
        }
        if self.spare.len() != w as usize * h as usize * 4 {
            return Err(Error::new(E_FAIL, "Magnifier did not return a complete frame"));
        }
        patch.changed = moved || self.spare != patch.pixels;
        if patch.changed {
            std::mem::swap(&mut self.spare, &mut patch.pixels);
        }
        self.rect = patch.rect;
        Ok(())
    }
}

impl Drop for Lens {
    fn drop(&mut self) {
        if !self.host.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.host);
            }
        }
    }
}

fn sample(lenses: &mut Vec<Lens>, batch: &mut Batch) -> Result<()> {
    lenses.truncate(batch.patches.len());
    for (i, p) in batch.patches.iter_mut().enumerate() {
        if i == lenses.len() {
            lenses.push(Lens::new()?);
        }
        lenses[i].grab(p, &batch.exclude)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn padded_rows_must_fit_the_received_image() {
        let mut h = MAGIMAGEHEADER { width: 3, height: 2, offset: 4, stride: 16, cbSize: 32, ..Default::default() };
        assert_eq!(layout(h), Some((12, 16, 4)));
        h.cbSize -= 1;
        assert!(layout(h).is_none());
        h.stride = 8;
        assert!(layout(h).is_none());
    }
    #[test]
    fn separate_top_and_bottom_strips() {
        let mut v = Vec::new();
        let r = RECT { left: -500, top: 900, right: -300, bottom: 960 };
        add_area(&mut v, r);
        add_area(&mut v, RECT { left: -299, right: -40, ..r });
        add_area(&mut v, RECT { top: 0, bottom: 40, ..r });
        assert_eq!(v.len(), 2);
        assert!(contains(v[0], r));
        assert_eq!(v[0].right, -40);
    }
}
