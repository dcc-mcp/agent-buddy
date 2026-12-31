//! High-performance native 60fps Windows layered click-through Swarm Cursor overlay.
//!
//! Performance optimizations for 16–32+ parallel agents:
//! - Dirty-rect partial buffer clear (only zeros regions painted on the previous frame)
//! - Bounded LRU alpha-mask text cache (0 Win32 GDI `DrawTextW` calls/frame in steady state)
//! - Auto-LOD (`Full` / `Compact` / `Hive`) + 4-iteration 2D pill repulsion (< 5µs for 32 agents)
//! - Optional right-edge Swarm Command Dock telemetry feed

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use agent_buddy_protocol::skin::{
    SwarmBodyShape, SwarmCursorEffect, SwarmCursorEvent, SwarmCursorLod, SwarmCursorTool,
    SwarmDockMode, SwarmGoopMood, SwarmOverlaySettings,
};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
    BLENDFUNCTION, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW,
    DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CALCRECT, DT_LEFT, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FF_SWISS, FW_MEDIUM, FW_SEMIBOLD,
    GetMonitorInfoW, HBITMAP, HDC, HFONT, HGDIOBJ, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow, OUT_DEFAULT_PRECIS,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GW_HWNDPREV, GWL_EXSTYLE, GetCursorPos,
    GetForegroundWindow, GetSystemMetrics, GetWindow, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, IsIconic, IsWindow,
    IsWindowVisible, IsZoomed, PostMessageW, RegisterClassW, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowDisplayAffinity,
    SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    WM_APP, WM_CLOSE, WM_DESTROY, WM_NCHITTEST, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

use super::SwarmOverlayConfig;
use super::canvas::{
    Canvas, CursorLodStyle, Rgba, compute_desired_pill_rect, draw_swarm_cursor_chrome,
    format_cursor_title,
};
use super::goop::{GoopSceneContext, draw_goop_scene_with_context};
use super::state::{MotionDemand, SwarmSceneState, exp_smooth, resolve_pill_repulsion};

#[cfg(test)]
mod footprint_tests;
mod pacing;
mod panes;
mod scan;
use super::{BodyForm, WindowReview};
use pacing::{EnvironmentProfile, PerfGovernor, PerfTier};

const OVERLAY_CLASS: &str = "DCC.Buddy.Overlay.v1";
const WM_SWARM_WAKE: u32 = WM_APP + 11;
const MAX_SURFACE_DIM: i32 = 4096;
const TEXT_CACHE_MAX_ENTRIES: usize = 512;

const FONT_TITLE: u8 = 0;
const FONT_DETAIL: u8 = 1;
const FONT_BADGE: u8 = 2;
const FONT_COMPACT: u8 = 3;

#[derive(Debug)]
enum PendingOp {
    Event(Box<SwarmCursorEvent>, Option<BodyForm>),
    Configure(Box<SwarmOverlaySettings>),
    Clear,
    Yield(mpsc::SyncSender<bool>),
    Restore,
}

struct SharedQueue {
    ops: Mutex<Vec<PendingOp>>,
    stop: AtomicBool,
}

/// Replace the pending op queue with `replacement`, retaining terminal
/// lifecycle ops (whole-window clears and per-agent removals). When the last
/// companion leaves a window the planner queues a `Clear` and drops its
/// `active_by_hwnd` record, so restore cannot replay it; dropping such an op
/// here leaves an ended companion visible after the capture yield. Ordinary
/// events/configuration are replayed by the next snapshot and can be discarded.
fn preserve_terminal_ops_and_replace_with(ops: &mut Vec<PendingOp>, replacement: PendingOp) {
    let mut terminal: Vec<PendingOp> = ops.drain(..).filter(|op| op.is_terminal()).collect();
    terminal.push(replacement);
    *ops = terminal;
}

/// Compact an over-full render queue without losing terminal lifecycle ops.
///
/// The worker can fall behind by thousands of events under heavy load. A plain
/// `drain(..N)` would drop queued removals and whole-window clears: the planner
/// has already dropped those agents from its tracked IDs, so later snapshots
/// never resend them, and planned cursors now bypass TTL expiry. Losing one
/// would leave an ended companion visible until a window clear/destruction.
///
/// Drop the oldest *ordinary* ops until the queue fits, keeping every terminal
/// op, handshake, and the most recent `keep` ordinary updates. Relative order is
/// preserved so a retention cannot replay an update after its removal.
fn compact_queue_preserving_terminal_ops(ops: &mut Vec<PendingOp>, keep: usize) {
    if ops.len() <= 4096 {
        return;
    }
    let ordinary_total = ops
        .iter()
        .filter(|op| !op.is_terminal() && !matches!(op, PendingOp::Yield(_) | PendingOp::Restore))
        .count();
    let mut ordinary_drop = ordinary_total.saturating_sub(keep);
    ops.retain(|op| {
        if op.is_terminal() || matches!(op, PendingOp::Yield(_) | PendingOp::Restore) {
            return true;
        }
        if ordinary_drop > 0 {
            ordinary_drop -= 1;
            false
        } else {
            true
        }
    });
}

impl PendingOp {
    // Only collapse adjacent, identical planner projections. Never jump over a
    // lifecycle boundary or conflate two explicit user gestures.
    fn repeats_status(&self, event: &SwarmCursorEvent, form: Option<BodyForm>) -> bool {
        matches!(self, Self::Event(prev, Some(old_form))
            if Some(*old_form) == form
                && !event.remove
                && matches!(event.effect, SwarmCursorEffect::Scan | SwarmCursorEffect::Assemble)
                && event.gesture.is_none()
                && event.bubble.is_none()
                && prev.as_ref() == event)
    }

    fn is_terminal(&self) -> bool {
        match self {
            PendingOp::Clear => true,
            PendingOp::Event(event, _) => event.remove,
            _ => false,
        }
    }
}

pub(super) struct WindowsSwarmOverlay {
    hwnd_raw: usize,
    queue: Arc<SharedQueue>,
    thread: Option<JoinHandle<()>>,
}

impl WindowsSwarmOverlay {
    pub(super) fn start(
        config: SwarmOverlayConfig,
        review: Option<WindowReview>,
    ) -> Result<Self, String> {
        let queue = Arc::new(SharedQueue {
            ops: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
        });
        let queue_for_thread = Arc::clone(&queue);
        let (ready_tx, ready_rx) = mpsc::channel::<Result<usize, String>>();

        let thread = thread::Builder::new()
            .name("agent-buddy-overlay".into())
            .spawn(move || run_overlay_thread(config, review, queue_for_thread, ready_tx))
            .map_err(|error| format!("spawn swarm cursor thread: {error}"))?;

        let hwnd_raw = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| {
                // A delayed worker can finish creating its HWND after the
                // caller has given up. Do not leave it polling indefinitely.
                queue.stop.store(true, Ordering::Release);
                "swarm cursor overlay failed to start in time".to_owned()
            })??;

        Ok(Self {
            hwnd_raw,
            queue,
            thread: Some(thread),
        })
    }

    pub(super) fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    pub(super) fn hwnd_raw(&self) -> u64 {
        self.hwnd_raw as u64
    }

    /// Fire-and-forget enqueue (< 5µs). Never blocks on rendering or animations.
    pub(super) fn push_event(&self, event: SwarmCursorEvent) {
        self.enqueue_event(event, None);
    }

    #[cfg(test)]
    pub(super) fn push_planned_event(&self, event: SwarmCursorEvent) {
        self.push_presented_event(event, BodyForm::Skin);
    }

    pub(super) fn push_presented_event(&self, event: SwarmCursorEvent, form: BodyForm) {
        self.enqueue_event(event, Some(form));
    }

    fn enqueue_event(&self, event: SwarmCursorEvent, planned: Option<BodyForm>) {
        if let Ok(mut guard) = self.queue.ops.lock() {
            if guard
                .last()
                .is_some_and(|op| op.repeats_status(&event, planned))
            {
                return;
            }
            // Preserve queued removals/clears across compaction; only coalesce
            // ordinary updates. Removing a terminal op here would strand an
            // ended companion on screen because the planner cannot replay it.
            compact_queue_preserving_terminal_ops(&mut guard, 2048);
            guard.push(PendingOp::Event(Box::new(event), planned));
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd_raw as *mut _)),
                WM_SWARM_WAKE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub(super) fn configure(&self, settings: SwarmOverlaySettings) {
        if let Ok(mut guard) = self.queue.ops.lock() {
            guard.push(PendingOp::Configure(Box::new(settings)));
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd_raw as *mut _)),
                WM_SWARM_WAKE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub(super) fn clear(&self) {
        if let Ok(mut guard) = self.queue.ops.lock() {
            guard.clear();
            guard.push(PendingOp::Clear);
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd_raw as *mut _)),
                WM_SWARM_WAKE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub(super) fn begin_yield(&self) -> Option<mpsc::Receiver<bool>> {
        if self.queue.stop.load(Ordering::Acquire) {
            let (ack_tx, ack_rx) = mpsc::sync_channel(1);
            let _ = ack_tx.send(true);
            return Some(ack_rx);
        }
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        if let Ok(mut guard) = self.queue.ops.lock() {
            // Preserve pending clears/removals across the capture hide. The
            // planner will not replay a whole-window clear after the last
            // companion leaves (it drops that window's tracking record), and
            // per-agent removals are not resent on restore either. Ordinary
            // events/configuration are replayed on the next snapshot.
            preserve_terminal_ops_and_replace_with(&mut guard, PendingOp::Yield(ack_tx));
        } else {
            return None;
        }
        let posted = unsafe {
            PostMessageW(
                Some(HWND(self.hwnd_raw as *mut _)),
                WM_SWARM_WAKE,
                WPARAM(0),
                LPARAM(0),
            )
        };
        if posted.is_err() {
            return None;
        }
        Some(ack_rx)
    }

    pub(super) fn yield_sync(&self, timeout: Duration) -> bool {
        let Some(ack_rx) = self.begin_yield() else {
            return false;
        };
        ack_rx.recv_timeout(timeout).unwrap_or(false)
    }

    pub(super) fn restore(&self) {
        if let Ok(mut guard) = self.queue.ops.lock() {
            guard.push(PendingOp::Restore);
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd_raw as *mut _)),
                WM_SWARM_WAKE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    pub(super) fn stop(&mut self) {
        self.queue.stop.store(true, Ordering::Release);
        if self.hwnd_raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.hwnd_raw as *mut _)),
                    WM_CLOSE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WindowsSwarmOverlay {
    fn drop(&mut self) {
        self.stop();
    }
}

struct DibSurface {
    dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl DibSurface {
    fn new(width: i32, height: i32) -> Result<Self, String> {
        let w = width.clamp(1, MAX_SURFACE_DIM);
        let h = height.clamp(1, MAX_SURFACE_DIM);
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err("CreateCompatibleDC failed".into());
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| format!("CreateDIBSection failed: {e}"))?;
            if bitmap.is_invalid() || bits.is_null() {
                let _ = DeleteDC(dc);
                return Err("CreateDIBSection returned null buffer".into());
            }
            let old_bitmap = SelectObject(dc, HGDIOBJ(bitmap.0));
            Ok(Self {
                dc,
                bitmap,
                old_bitmap,
                bits: bits.cast::<u8>(),
                width: w,
                height: h,
            })
        }
    }

    fn pixels(&self) -> &[u8] {
        let len = (self.width as usize) * (self.height as usize) * 4;
        unsafe { std::slice::from_raw_parts(self.bits, len) }
    }

    fn pixels_mut(&mut self) -> &mut [u8] {
        let len = (self.width as usize) * (self.height as usize) * 4;
        unsafe { std::slice::from_raw_parts_mut(self.bits, len) }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.dc, self.old_bitmap);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

const TEXT_CACHE_PER_SLOT: usize = TEXT_CACHE_MAX_ENTRIES / 4;

struct CachedTextMask {
    width: i32,
    height: i32,
    alpha: Vec<u8>,
}

/// High-speed GDI text rasterizer backed by a per-slot alpha-mask cache.
/// Zero heap allocations on cache hit and zero Win32 GDI calls in steady state.
struct TextRasterizer {
    scratch: DibSurface,
    fonts: [HFONT; 4],
    scale_q: u32,
    caches: [HashMap<String, CachedTextMask>; 4],
}

impl TextRasterizer {
    fn new(font_scale: f32) -> Result<Self, String> {
        let clamped = font_scale.clamp(0.58, 4.5);
        let scale_q = (clamped * 20.0).round() as u32;
        let scratch_w = (1024.0 * clamped.max(1.0)).round() as i32;
        let scratch_h = (96.0 * clamped.max(1.0)).round() as i32;
        let scratch = DibSurface::new(scratch_w.clamp(1024, 2560), scratch_h.clamp(96, 320))?;
        let font_title = create_ui_font((15.5 * clamped).round() as i32, FW_SEMIBOLD.0 as i32);
        let font_detail = create_ui_font((13.0 * clamped).round() as i32, FW_MEDIUM.0 as i32);
        let font_badge = create_ui_font((12.0 * clamped).round() as i32, FW_SEMIBOLD.0 as i32);
        let font_compact = create_ui_font((12.5 * clamped).round() as i32, FW_SEMIBOLD.0 as i32);
        Ok(Self {
            scratch,
            fonts: [font_title, font_detail, font_badge, font_compact],
            scale_q,
            caches: [
                HashMap::with_capacity(64),
                HashMap::with_capacity(64),
                HashMap::with_capacity(32),
                HashMap::with_capacity(64),
            ],
        })
    }

    fn get_or_rasterize(&mut self, slot: u8, text: &str) -> &CachedTextMask {
        let idx = usize::from(slot.min(3));
        if !self.caches[idx].contains_key(text) {
            if self.caches[idx].len() >= TEXT_CACHE_PER_SLOT {
                // Evict half on overflow to keep amortized O(1) lookup with bounded RAM
                let to_drop: Vec<String> = self.caches[idx]
                    .keys()
                    .take(TEXT_CACHE_PER_SLOT / 2)
                    .cloned()
                    .collect();
                for k in to_drop {
                    self.caches[idx].remove(&k);
                }
            }
            let mask = self.rasterize_uncached(slot, text);
            self.caches[idx].insert(text.to_owned(), mask);
        }
        &self.caches[idx][text]
    }

    fn rasterize_uncached(&mut self, slot: u8, text: &str) -> CachedTextMask {
        if text.is_empty() {
            return CachedTextMask {
                width: 0,
                height: 0,
                alpha: Vec::new(),
            };
        }
        let font = self.fonts[usize::from(slot.min(3))];
        let mut wide = to_wide(text);
        let text_len = wide.len().saturating_sub(1);
        let mut measure = RECT {
            left: 0,
            top: 0,
            right: self.scratch.width,
            bottom: self.scratch.height,
        };
        unsafe {
            let old = SelectObject(self.scratch.dc, HGDIOBJ(font.0));
            let _ = DrawTextW(
                self.scratch.dc,
                &mut wide[..text_len],
                &mut measure,
                DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
            );
            let _ = SelectObject(self.scratch.dc, old);
        }
        let w = (measure.right - measure.left + 2).clamp(1, self.scratch.width);
        let h = (measure.bottom - measure.top + 2).clamp(1, self.scratch.height);
        let stride = self.scratch.width as usize;
        let active_bytes = (h as usize) * stride * 4;
        self.scratch.pixels_mut()[..active_bytes].fill(0);

        let mut draw_rect = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        unsafe {
            let old = SelectObject(self.scratch.dc, HGDIOBJ(font.0));
            SetBkMode(self.scratch.dc, TRANSPARENT);
            SetTextColor(self.scratch.dc, COLORREF(0x00FF_FFFF));
            let _ = DrawTextW(
                self.scratch.dc,
                &mut wide[..text_len],
                &mut draw_rect,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            let _ = SelectObject(self.scratch.dc, old);
        }

        let src = self.scratch.pixels();
        let mut alpha = vec![0u8; (w * h) as usize];
        for y in 0..h {
            let row_off = (y as usize) * stride * 4;
            let dst_off = (y * w) as usize;
            for x in 0..w {
                let sidx = row_off + (x as usize) * 4;
                let lum = src[sidx].max(src[sidx + 1]).max(src[sidx + 2]);
                alpha[dst_off + x as usize] = lum;
            }
        }
        CachedTextMask {
            width: w,
            height: h,
            alpha,
        }
    }

    fn measure_width(&mut self, slot: u8, text: &str) -> i32 {
        self.get_or_rasterize(slot, text).width
    }

    /// Composite cached antialiased text mask into `canvas` with integer premultiplied alpha.
    fn draw_into(
        &mut self,
        canvas: &mut Canvas<'_>,
        slot: u8,
        text: &str,
        dest_rect: [i32; 4],
        color: Rgba,
    ) {
        if text.is_empty() || color.a == 0 {
            return;
        }
        let mask = self.get_or_rasterize(slot, text);
        if mask.width <= 0 || mask.height <= 0 {
            return;
        }
        let max_w = (dest_rect[2] - dest_rect[0]).max(0).min(mask.width);
        let box_h = (dest_rect[3] - dest_rect[1]).max(0);
        let y_off = ((box_h - mask.height) / 2).max(0);
        let draw_h = mask.height.min(box_h.max(mask.height));
        let base_y = dest_rect[1] + y_off;
        let dx0 = dest_rect[0].max(0);
        let dx1 = (dest_rect[0] + max_w).min(canvas.width);
        let dy0 = base_y.max(0);
        let dy1 = (base_y + draw_h).min(canvas.height);
        if dx1 <= dx0 || dy1 <= dy0 {
            return;
        }
        canvas.mark_dirty(dx0, dy0, dx1, dy1);

        let ca = u32::from(color.a);
        let cb = u32::from(color.b);
        let cg = u32::from(color.g);
        let cr = u32::from(color.r);
        let canvas_w = canvas.width as usize;
        let mask_w = mask.width as usize;
        let x_src_start = (dx0 - dest_rect[0]) as usize;
        let x_len = (dx1 - dx0) as usize;
        let dx0_u = dx0 as usize;

        for dy in dy0..dy1 {
            let sy = (dy - base_y) as usize;
            let src_row = &mask.alpha[sy * mask_w + x_src_start..sy * mask_w + x_src_start + x_len];
            let dst_row_start = ((dy as usize) * canvas_w + dx0_u) * 4;
            let dst_row = &mut canvas.pixels[dst_row_start..dst_row_start + x_len * 4];
            for (dst_px, &cov_u8) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(src_row) {
                if cov_u8 == 0 {
                    continue;
                }
                let a_u32 = (ca * u32::from(cov_u8) + 127) / 255;
                if a_u32 == 0 {
                    continue;
                }
                let sb = (cb * a_u32 + 127) / 255;
                let sg = (cg * a_u32 + 127) / 255;
                let sr = (cr * a_u32 + 127) / 255;
                if dst_px[3] == 0 {
                    dst_px[0] = sb as u8;
                    dst_px[1] = sg as u8;
                    dst_px[2] = sr as u8;
                    dst_px[3] = a_u32 as u8;
                } else {
                    let inv = 255 - a_u32;
                    dst_px[0] = (sb + (u32::from(dst_px[0]) * inv + 127) / 255).min(255) as u8;
                    dst_px[1] = (sg + (u32::from(dst_px[1]) * inv + 127) / 255).min(255) as u8;
                    dst_px[2] = (sr + (u32::from(dst_px[2]) * inv + 127) / 255).min(255) as u8;
                    dst_px[3] = (a_u32 + (u32::from(dst_px[3]) * inv + 127) / 255).min(255) as u8;
                }
            }
        }
    }
}

impl Drop for TextRasterizer {
    fn drop(&mut self) {
        unsafe {
            for font in self.fonts {
                if !font.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(font.0));
                }
            }
        }
    }
}

fn create_ui_font(height: i32, weight: i32) -> HFONT {
    let face = to_wide("Segoe UI");
    unsafe {
        CreateFontW(
            -height.max(10),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            PCWSTR(face.as_ptr()),
        )
    }
}

fn to_wide(text: &str) -> Vec<u16> {
    OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn is_window_topmost(hwnd: HWND) -> bool {
    let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    (ex & WS_EX_TOPMOST.0) != 0
}

fn is_window_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    let res = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast::<core::ffi::c_void>(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    res.is_ok() && cloaked != 0
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

/// Returns `true` when `target_hwnd` is a maximized window currently unoccluded at the
/// top of the normal Z-band (either foreground/same-PID or with no visible normal-band
/// window of another process above it).
///
/// Fullscreen / maximized DX12 flip-model windows such as Unreal Engine 5 (`UnrealWindow`)
/// can engage Windows 11 DWM Independent Flip / MPO and silently occlude non-topmost
/// `WS_EX_LAYERED` overlays even when `GW_HWNDPREV == overlay_hwnd`. Promoting the overlay
/// to `HWND_TOPMOST` strictly while `target_hwnd` is maximized and unoccluded keeps the
/// companion crisp and visible over UE 5.7, while immediately demoting it back to
/// `HWND_NOTOPMOST` the instant another window rises above `target_hwnd` or it un-maximizes.
fn is_maximized_target_unoccluded(
    overlay_hwnd: HWND,
    target_hwnd: HWND,
    is_maximized: bool,
) -> bool {
    if !is_maximized || target_hwnd.0.is_null() {
        return false;
    }
    let target_pid = window_pid(target_hwnd);
    let overlay_pid = window_pid(overlay_hwnd);
    let mut cur = target_hwnd;
    for _ in 0..512 {
        let Ok(prev) = (unsafe { GetWindow(cur, GW_HWNDPREV) }) else {
            break;
        };
        if prev.0.is_null() {
            break;
        }
        cur = prev;
        if prev == overlay_hwnd || is_window_topmost(prev) {
            continue;
        }
        if unsafe { !IsWindowVisible(prev).as_bool() || IsIconic(prev).as_bool() } {
            continue;
        }
        let prev_pid = window_pid(prev);
        if prev_pid == target_pid || (overlay_pid != 0 && prev_pid == overlay_pid) {
            continue;
        }
        let mut r = RECT::default();
        if unsafe { GetWindowRect(prev, &mut r) }.is_ok()
            && (r.right - r.left) > 16
            && (r.bottom - r.top) > 16
            && !is_window_cloaked(prev)
        {
            return false;
        }
    }
    true
}

/// Keep `overlay_hwnd` in the exact same Z-band as `target_hwnd` and positioned
/// immediately ABOVE `target_hwnd` (strictly BELOW any window covering `target_hwnd`!).
///
/// For maximized unoccluded targets (e.g., DX12 Unreal Engine 5.7), temporarily promotes
/// `overlay_hwnd` into the topmost band so DWM MPO/DirectFlip cannot hide it, and drops
/// it back to `HWND_NOTOPMOST` immediately once occluded or restored.
fn sync_overlay_z_order(
    overlay_hwnd: HWND,
    target_hwnd: HWND,
    is_maximized: bool,
    ensure_shown: bool,
) {
    if target_hwnd.0.is_null() {
        let need_topmost = !is_window_topmost(overlay_hwnd);
        let need_show = ensure_shown && unsafe { !IsWindowVisible(overlay_hwnd).as_bool() };
        // Keep Desktop Stage above any temporarily promoted maximized-window overlay
        let has_prev = unsafe { GetWindow(overlay_hwnd, GW_HWNDPREV) }
            .map(|h| !h.0.is_null())
            .unwrap_or(false);
        if need_topmost || need_show || (ensure_shown && has_prev) {
            let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            if need_show {
                flags |= SWP_SHOWWINDOW;
            }
            unsafe {
                let _ = SetWindowPos(overlay_hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            }
        }
        return;
    }

    let promoted_maximized =
        is_maximized_target_unoccluded(overlay_hwnd, target_hwnd, is_maximized);
    let want_topmost = is_window_topmost(target_hwnd) || promoted_maximized;
    let overlay_topmost = is_window_topmost(overlay_hwnd);

    if promoted_maximized {
        let need_show = ensure_shown && unsafe { !IsWindowVisible(overlay_hwnd).as_bool() };
        if !overlay_topmost || need_show {
            let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            if need_show {
                flags |= SWP_SHOWWINDOW;
            }
            unsafe {
                let _ = SetWindowPos(overlay_hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            }
        }
        return;
    }

    if overlay_topmost == want_topmost
        && let Ok(immediate_above) = unsafe { GetWindow(target_hwnd, GW_HWNDPREV) }
        && (immediate_above == overlay_hwnd || panes::group(immediate_above) == overlay_hwnd)
    {
        if ensure_shown && unsafe { !IsWindowVisible(overlay_hwnd).as_bool() } {
            unsafe {
                let _ = SetWindowPos(
                    overlay_hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
                );
            }
        }
        return;
    }

    if overlay_topmost != want_topmost {
        let band = if want_topmost {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        unsafe {
            let _ = SetWindowPos(
                overlay_hwnd,
                Some(band),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }

    let mut cur = target_hwnd;
    let mut insert_after: Option<HWND> = None;
    for _ in 0..512 {
        let Ok(prev) = (unsafe { GetWindow(cur, GW_HWNDPREV) }) else {
            break;
        };
        if prev.0.is_null() {
            break;
        }
        cur = prev;
        if prev == overlay_hwnd {
            continue;
        }
        if is_window_topmost(prev) == want_topmost {
            insert_after = Some(prev);
            break;
        }
    }

    let z_anchor = insert_after.unwrap_or(if want_topmost { HWND_TOPMOST } else { HWND_TOP });
    let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    if ensure_shown {
        flags |= SWP_SHOWWINDOW;
    }
    unsafe {
        let _ = SetWindowPos(overlay_hwnd, Some(z_anchor), 0, 0, 0, 0, flags);
    }
}

#[derive(Debug, Clone, Copy)]
struct TargetWindowGeometry {
    bounds: [i32; 4],
    is_maximized: bool,
    placement: super::placement::Placement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DesktopStageLock {
    hmon: HMONITOR,
    monitor_bounds: [i32; 4],
    work_bounds: [i32; 4],
}

/// Caches target window geometry behind cheap Win32 kernel checks (`GetWindowRect`,
/// `IsWindowVisible`, `IsIconic`, `IsZoomed`), querying DWM ALPC (`DwmGetWindowAttribute`)
/// only when the window moves/resizes/toggles or every 200ms for cloaking checks.
#[derive(Default)]
struct TargetGeometryCache {
    geom: Option<TargetWindowGeometry>,
    raw_rect: RECT,
    visible: bool,
    iconic: bool,
    zoomed: bool,
    desktop_lock: Option<DesktopStageLock>,
    foreground_rect_local: Option<[i32; 4]>,
    dwm_checked_at: Option<Instant>,
}

fn query_foreground_rect_local(fg: HWND, overlay_hwnd: HWND, bounds: [i32; 4]) -> Option<[i32; 4]> {
    if fg.0.is_null() || fg == overlay_hwnd || panes::group(fg) == overlay_hwnd {
        return None;
    }
    if unsafe { !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() } {
        return None;
    }
    let mut r = RECT::default();
    if unsafe { GetWindowRect(fg, &mut r) }.is_err() {
        return None;
    }
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    if w <= 64 || h <= 64 {
        return None;
    }
    Some([r.left - bounds[0], r.top - bounds[1], w, h])
}

impl TargetGeometryCache {
    fn seed(
        &mut self,
        target: HWND,
        overlay_hwnd: HWND,
        geom: TargetWindowGeometry,
        desktop_lock: Option<DesktopStageLock>,
        now: Instant,
    ) {
        self.geom = Some(geom);
        self.dwm_checked_at = Some(now);
        if target.0.is_null() {
            self.desktop_lock = desktop_lock;
            let foreground = unsafe { GetForegroundWindow() };
            self.foreground_rect_local =
                query_foreground_rect_local(foreground, overlay_hwnd, geom.placement.bounds);
        } else {
            let _ = unsafe { GetWindowRect(target, &mut self.raw_rect) };
            self.visible = unsafe { IsWindowVisible(target).as_bool() };
            self.iconic = unsafe { IsIconic(target).as_bool() };
            self.zoomed = unsafe { IsZoomed(target).as_bool() };
            self.foreground_rect_local = None;
        }
    }

    fn query(
        &mut self,
        target: HWND,
        overlay_hwnd: HWND,
        now: Instant,
    ) -> Option<TargetWindowGeometry> {
        const DWM_REFRESH_INTERVAL: Duration = Duration::from_millis(200);
        if target.0.is_null() {
            return self.refresh_desktop_stage_with(now, query_desktop_stage_geometry, |bounds| {
                let foreground = unsafe { GetForegroundWindow() };
                query_foreground_rect_local(foreground, overlay_hwnd, bounds)
            });
        }

        if unsafe { !IsWindow(Some(target)).as_bool() } {
            self.geom = None;
            return None;
        }
        let visible = unsafe { IsWindowVisible(target).as_bool() };
        let iconic = unsafe { IsIconic(target).as_bool() };
        if !visible || iconic {
            let hidden = TargetWindowGeometry {
                bounds: [0, 0, 0, 0],
                is_maximized: false,
                placement: super::placement::Placement::inside([0, 0, 0, 0]),
            };
            self.visible = visible;
            self.iconic = iconic;
            self.geom = Some(hidden);
            self.dwm_checked_at = Some(now);
            return Some(hidden);
        }
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(target, &mut rect) }.is_err() {
            return query_target_geometry(target);
        }
        let zoomed = unsafe { IsZoomed(target).as_bool() };
        if let Some(cached) = self.geom
            && rect == self.raw_rect
            && visible == self.visible
            && iconic == self.iconic
            && zoomed == self.zoomed
            && self
                .dwm_checked_at
                .is_some_and(|t| now.saturating_duration_since(t) < DWM_REFRESH_INTERVAL)
        {
            return Some(cached);
        }

        let next = query_target_geometry(target)?;
        self.raw_rect = rect;
        self.visible = visible;
        self.iconic = iconic;
        self.zoomed = zoomed;
        self.geom = Some(next);
        self.dwm_checked_at = Some(now);
        Some(next)
    }

    fn refresh_desktop_stage_with<Q, F>(
        &mut self,
        now: Instant,
        query: Q,
        foreground_rect: F,
    ) -> Option<TargetWindowGeometry>
    where
        Q: FnOnce(Option<DesktopStageLock>) -> Option<(TargetWindowGeometry, DesktopStageLock)>,
        F: FnOnce([i32; 4]) -> Option<[i32; 4]>,
    {
        const DWM_REFRESH_INTERVAL: Duration = Duration::from_millis(200);
        if let Some(cached) = self.geom
            && self
                .dwm_checked_at
                .is_some_and(|t| now.saturating_duration_since(t) < DWM_REFRESH_INTERVAL)
        {
            return Some(cached);
        }
        let (next, lock) = query(self.desktop_lock)?;
        if self.geom.is_none_or(|cached| cached.bounds != next.bounds) {
            self.foreground_rect_local = foreground_rect(next.placement.bounds);
        }
        self.desktop_lock = Some(lock);
        self.geom = Some(next);
        self.dwm_checked_at = Some(now);
        Some(next)
    }
}

fn desktop_stage_bounds(virtual_bounds: [i32; 4], work_bounds: [i32; 4]) -> [i32; 4] {
    let virtual_width = virtual_bounds[2];
    let virtual_height = virtual_bounds[3];
    let work_width = work_bounds[2];
    let work_height = work_bounds[3];
    if (virtual_width > work_width + 32 || virtual_height > work_height + 32)
        && virtual_width > 0
        && virtual_height > 0
        && virtual_width <= MAX_SURFACE_DIM
        && virtual_height <= MAX_SURFACE_DIM
    {
        virtual_bounds
    } else {
        [
            work_bounds[0],
            work_bounds[1],
            work_width.clamp(1, MAX_SURFACE_DIM),
            work_height.clamp(1, MAX_SURFACE_DIM),
        ]
    }
}

fn monitor_stage_lock(hmon: HMONITOR) -> Option<DesktopStageLock> {
    if hmon.is_invalid() {
        return None;
    }
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(hmon, &mut mi).as_bool() } {
        return None;
    }
    Some(DesktopStageLock {
        hmon,
        monitor_bounds: [
            mi.rcMonitor.left,
            mi.rcMonitor.top,
            mi.rcMonitor.right - mi.rcMonitor.left,
            mi.rcMonitor.bottom - mi.rcMonitor.top,
        ],
        work_bounds: [
            mi.rcWork.left,
            mi.rcWork.top,
            mi.rcWork.right - mi.rcWork.left,
            mi.rcWork.bottom - mi.rcWork.top,
        ],
    })
}

fn desktop_stage_lock(preferred: Option<DesktopStageLock>) -> Option<DesktopStageLock> {
    if let Some(lock) = preferred {
        if let Some(current) = monitor_stage_lock(lock.hmon) {
            return Some(current);
        }
        let primary = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
        return monitor_stage_lock(primary);
    }
    let hmon = {
        let foreground = unsafe { GetForegroundWindow() };
        if !foreground.0.is_null() {
            unsafe { MonitorFromWindow(foreground, MONITOR_DEFAULTTOPRIMARY) }
        } else {
            unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }
        }
    };
    monitor_stage_lock(hmon)
}

fn query_desktop_stage_geometry(
    preferred: Option<DesktopStageLock>,
) -> Option<(TargetWindowGeometry, DesktopStageLock)> {
    let virtual_bounds = [
        unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) },
        unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) },
        unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) },
        unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) },
    ];
    let lock = desktop_stage_lock(preferred)?;
    let bounds = desktop_stage_bounds(virtual_bounds, lock.work_bounds);
    Some((
        TargetWindowGeometry {
            bounds,
            is_maximized: false,
            placement: super::placement::Placement::inside(bounds),
        },
        lock,
    ))
}

fn query_target_geometry(target: HWND) -> Option<TargetWindowGeometry> {
    if target.0.is_null() {
        return query_desktop_stage_geometry(None).map(|(geometry, _)| geometry);
    }
    if unsafe { !IsWindow(Some(target)).as_bool() } {
        return None;
    }
    if unsafe { !IsWindowVisible(target).as_bool() || IsIconic(target).as_bool() }
        || is_window_cloaked(target)
    {
        return Some(TargetWindowGeometry {
            bounds: [0, 0, 0, 0],
            is_maximized: false,
            placement: super::placement::Placement::inside([0, 0, 0, 0]),
        });
    }

    let mut rect = RECT::default();
    let dwm_ok = unsafe {
        DwmGetWindowAttribute(
            target,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast::<core::ffi::c_void>(),
            std::mem::size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if !dwm_ok && unsafe { GetWindowRect(target, &mut rect) }.is_err() {
        return None;
    }

    let zoomed = unsafe { IsZoomed(target).as_bool() };
    let mut is_maximized = zoomed;
    let mut work_area = None;

    // Intersect maximized / fullscreen windows with their monitor's visible work area (`rcWork`)
    // so Windows' `-8px` maximized border overhang never clips the 4-edge frame off-screen
    // or bleeds onto adjacent monitors / taskbars!
    let hmon = unsafe { MonitorFromWindow(target, MONITOR_DEFAULTTONEAREST) };
    if !hmon.is_invalid() {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(hmon, &mut mi).as_bool() } {
            let work = mi.rcWork;
            work_area = Some([
                work.left,
                work.top,
                work.right - work.left,
                work.bottom - work.top,
            ]);
            let work_w = (work.right - work.left).max(1);
            let work_h = (work.bottom - work.top).max(1);
            let raw_w = rect.right - rect.left;
            let raw_h = rect.bottom - rect.top;
            if !is_maximized && raw_w >= work_w * 92 / 100 && raw_h >= work_h * 90 / 100 {
                is_maximized = true;
            }
            if zoomed {
                rect.left = rect.left.max(work.left);
                rect.top = rect.top.max(work.top);
                rect.right = rect.right.min(work.right);
                rect.bottom = rect.bottom.min(work.bottom);
            }
        }
    }

    let w = (rect.right - rect.left).clamp(0, MAX_SURFACE_DIM);
    let h = (rect.bottom - rect.top).clamp(0, MAX_SURFACE_DIM);
    let bounds = [rect.left, rect.top, w, h];
    let placement = if !is_maximized {
        work_area
            .map(|work| {
                super::placement::Placement::floating(
                    bounds,
                    work,
                    unsafe { GetDpiForWindow(target) }.max(96),
                )
            })
            .unwrap_or_else(|| super::placement::Placement::inside(bounds))
    } else {
        super::placement::Placement::inside(bounds)
    };
    Some(TargetWindowGeometry {
        bounds,
        is_maximized,
        placement,
    })
}

fn query_local_mouse(bounds: [i32; 4]) -> Option<[f32; 2]> {
    if bounds[2] <= 0 || bounds[3] <= 0 {
        return None;
    }
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return None;
    }
    let lx = pt.x - bounds[0];
    let ly = pt.y - bounds[1];
    if lx >= -24 && lx <= bounds[2] + 24 && ly >= -24 && ly <= bounds[3] + 24 {
        Some([lx as f32, ly as f32])
    } else {
        None
    }
}

struct DockRowText {
    label: String,
    label_rect: [i32; 4],
    pct: String,
    pct_rect: [i32; 4],
    rgb: (u8, u8, u8),
}

/// Transient failures retry the existing surface. Persistent failures let the
/// renderer recreate the worker on its next snapshot.
#[derive(Default)]
struct PresentationRetry {
    failures: u8,
    retry_at: Option<Instant>,
}

impl PresentationRetry {
    fn ready(&self, now: Instant) -> bool {
        self.retry_at.is_none_or(|at| now >= at)
    }
    fn failed(&mut self, now: Instant) -> bool {
        self.failures += 1;
        self.retry_at = Some(now + Duration::from_millis(100));
        self.failures < 3
    }
}

fn mouse_affects_scene(
    scene: &SwarmSceneState,
    local_mouse: Option<[f32; 2]>,
    prev_mouse: Option<[f32; 2]>,
    dpi: u32,
) -> bool {
    if local_mouse == prev_mouse {
        return false;
    }
    let dpi_scale = (f32::from(dpi.clamp(96, 384) as u16) / 96.0).clamp(1.0, 4.0);
    let hover_reach = 132.0 * dpi_scale;
    for c in scene.cursors.values() {
        let task_docked = c.on_rim || c.dock_slot.is_some_and(|slot| !slot.resting);
        let portrait = matches!(c.form, BodyForm::Portrait(_));
        if scene.skin.pet.gaze_follows_cursor && !task_docked && !portrait && !c.reduced_motion {
            return true;
        }
        let near = |pt: Option<[f32; 2]>| {
            pt.is_some_and(|[mx, my]| (mx - c.x as f32).hypot(my - c.y as f32) <= hover_reach)
        };
        if near(local_mouse) || near(prev_mouse) {
            return true;
        }
    }
    false
}

// The scan already identifies its target with four corners. Drawing a second
// breathing frame partitions the moving strip into many more layered windows.
// Keep the frame for other agents, explicit interactions and reduced motion.
fn scan_owns_frame(scene: &SwarmSceneState) -> bool {
    (!scene.reduced_motion || scene.review_scan)
        && !scene.cursors.is_empty()
        && scene.cursors.values().all(|c| {
            c.lifecycle_bound && c.activity == SwarmCursorEffect::Scan && c.scan_progress.is_some()
        })
}

fn local_status_entry(scene: &SwarmSceneState) -> bool {
    !scene.reduced_motion
        && !scene.cursors.is_empty()
        && scene.cursors.values().all(|c| {
            c.lifecycle_bound
                && c.highlight_rect.is_none()
                && matches!(
                    c.activity,
                    SwarmCursorEffect::Scan | SwarmCursorEffect::Assemble
                )
        })
}

/// Select the target-frame hue from the current semantic scenario.
///
/// Role colors remain on the body and cursor. The frame is safety feedback, so
/// terminal outcomes and human handoff take precedence over the role palette.
fn semantic_frame_rgb(scene: &SwarmSceneState) -> (u8, u8, u8) {
    let Some(cursor) = scene
        .cursors
        .values()
        .filter(|c| c.mood != SwarmGoopMood::Idle && c.merge_age.is_none())
        .max_by_key(|c| {
            let has_interaction = c.tool != SwarmCursorTool::Pointer || c.highlight_rect.is_some();
            (
                u8::from(has_interaction),
                u8::from(c.parent_id.is_some()),
                c.last_event_at,
            )
        })
    else {
        return scene.skin.primary_rgb();
    };

    use agent_buddy_protocol::skin::SwarmCursorImpression;
    if let Some(signal) = &cursor.signal {
        match signal.impression {
            SwarmCursorImpression::Warn => return crate::renderer::FRAME_DANGER_RGB,
            SwarmCursorImpression::Done => return crate::renderer::FRAME_SUCCESS_RGB,
            SwarmCursorImpression::Wait if signal.badge.as_deref() == Some("Human control") => {
                return crate::renderer::FRAME_WARNING_RGB;
            }
            _ => {}
        }
    }
    match cursor.mood {
        SwarmGoopMood::Warn => crate::renderer::FRAME_DANGER_RGB,
        SwarmGoopMood::Happy => crate::renderer::FRAME_SUCCESS_RGB,
        SwarmGoopMood::Look | SwarmGoopMood::Shy => crate::renderer::FRAME_SIGNAL_RGB,
        SwarmGoopMood::Work | SwarmGoopMood::Blink | SwarmGoopMood::Idle => cursor.rgb,
    }
}

fn run_overlay_thread(
    config: SwarmOverlayConfig,
    review: Option<WindowReview>,
    queue: Arc<SharedQueue>,
    ready_tx: mpsc::Sender<Result<usize, String>>,
) {
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let is_desktop_stage = config.target_window_handle == 0;
    let target_hwnd = HWND(config.target_window_handle as usize as *mut _);
    let init_sample = if is_desktop_stage {
        query_desktop_stage_geometry(None).map(|(geometry, lock)| (geometry, Some(lock)))
    } else {
        query_target_geometry(target_hwnd).map(|geometry| (geometry, None))
    };
    let Some((init_geom, init_desktop_lock)) = init_sample else {
        let _ = ready_tx.send(Err("target window handle is not a valid window".into()));
        return;
    };
    let mut bounds = init_geom.placement.bounds;

    let class_w = to_wide(OVERLAY_CLASS);
    let title_w = to_wide(super::OVERLAY_WINDOW_TITLE);
    let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let wc = WNDCLASSW {
        lpfnWndProc: Some(overlay_wnd_proc),
        hInstance: hinstance.into(),
        lpszClassName: PCWSTR(class_w.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let mut ex_style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
    if is_desktop_stage || is_window_topmost(target_hwnd) {
        ex_style |= WS_EX_TOPMOST;
    }
    if !config.capture_visible {
        ex_style |= WS_EX_TOOLWINDOW;
    }
    let init_w = bounds[2].max(64);
    let init_h = bounds[3].max(64);
    let hwnd = match unsafe {
        CreateWindowExW(
            ex_style,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
            bounds[0],
            bounds[1],
            1,
            1,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(error) => {
            let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {error}")));
            return;
        }
    };

    if queue.stop.load(Ordering::Acquire) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    }
    let review_scan = review.is_some_and(|mode| mode.scan);
    let mut panes =
        match panes::Panes::new(hwnd, target_hwnd, ex_style, config.capture_visible, review) {
            Ok(p) => p,
            Err(error) => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                let _ = ready_tx.send(Err(error));
                return;
            }
        };

    let mut surface = match DibSurface::new(init_w, init_h) {
        Ok(surface) => surface,
        Err(error) => {
            let _ = ready_tx.send(Err(error));
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        }
    };
    // Start hidden and commit a physical rectangle only for painted pixels.
    let mut clock = pacing::Clock::new();
    let user_reduced = super::config::reduced_motion_requested();
    let system_animation = crate::renderer::platform::system_animation_preference();
    let profile = EnvironmentProfile::detect();
    let review_enabled = cfg!(feature = "window-review")
        && review_scan
        && !is_desktop_stage
        && !user_reduced
        && panes.tracing();
    if review_scan && !panes.tracing() {
        eprintln!(
            "window-review: scan override disabled, no trace for {}",
            config.target_window_handle
        );
    }
    panes.set_review_scan(review_enabled);
    panes.scan_log(format_args!(
        "policy system_animation={system_animation:?} user_reduced={user_reduced} review_requested={review_scan} review_enabled={review_enabled} profile={profile:?}"
    ));
    let mut scene = SwarmSceneState {
        reduced_motion: user_reduced || system_animation == Some(false),
        review_scan: review_enabled,
        is_desktop_stage,
        ..Default::default()
    };
    scene.apply_settings(config.initial_settings);
    let init_dpi =
        unsafe { GetDpiForWindow(if is_desktop_stage { hwnd } else { target_hwnd }) }.max(96);
    scene.dpi = init_dpi;
    let init_scales = super::compute_adaptive_scales(
        init_dpi,
        surface.width,
        surface.height,
        scene.cursor_scale,
        scene.font_scale,
        scene.adaptive_resolution,
        scene.reference_height,
    );
    let mut text = match TextRasterizer::new(init_scales.font_scale) {
        Ok(text) => text,
        Err(err) => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            let _ = ready_tx.send(Err(err));
            return;
        }
    };
    let (init_pr, init_pg, init_pb) = scene.skin.primary_rgb();
    crate::renderer::platform::set_active_frame_accent_rgb(init_pr, init_pg, init_pb);
    let mut border_rgb = [f32::from(init_pr), f32::from(init_pg), f32::from(init_pb)];
    let mut border_seeded = false;
    let session_start = Instant::now();
    let mut last_tick = Instant::now();
    let mut last_export = Instant::now() - Duration::from_secs(1);
    let mut yielded = false;
    let mut presentation = PresentationRetry::default();
    let mut was_non_empty = false;
    let mut prev_dirty: Vec<[i32; 4]> = Vec::new();
    let mut need_full_clear = true;
    let mut governor = PerfGovernor::new(profile, scene.reduced_motion);
    let mut cached_dpi = init_dpi;
    let mut last_dpi_check = Instant::now();
    let mut prev_bounds = bounds;
    let mut prev_mouse: Option<[f32; 2]> = None;
    let mut presented_once = false;
    let mut cold_start = true;
    let mut pending_state_change = false;
    let mut prev_demand = MotionDemand::Burst;
    let mut last_present = Instant::now() - Duration::from_secs(1);
    let mut last_motion_gen = super::motion::ready_generation();
    let mut quiescent_since: Option<Instant> = None;
    let mut geom_cache = TargetGeometryCache::default();
    geom_cache.seed(
        target_hwnd,
        hwnd,
        init_geom,
        init_desktop_lock,
        Instant::now(),
    );
    let _ = super::vector_pack::current_design_pack();

    let _ = ready_tx.send(Ok(hwnd.0 as usize));

    let mut scan_priority = None;
    let mut previous_scan: Option<scan::ScanSample> = None;
    loop {
        if !governor.prioritize_scan() {
            scan_priority = None;
        }
        if !clock.wait() {
            break;
        }
        if queue.stop.load(Ordering::Acquire) {
            break;
        }
        // Drain pending IPC/planner ops on wake without bypassing frame pacing,
        // and ignore stale wake messages when no ops are queued and clock isn't due.
        let ops_empty = queue.ops.lock().is_ok_and(|ops| ops.is_empty());
        let motion_gen = super::motion::ready_generation();
        let motion_just_ready = motion_gen != last_motion_gen;
        if !clock.due() && ops_empty && !motion_just_ready {
            continue;
        }
        let now = Instant::now();
        let Some(next_geom) = geom_cache.query(target_hwnd, hwnd, now) else {
            break;
        };
        bounds = next_geom.placement.bounds;
        scene.target_bounds = Some(next_geom.bounds);
        scene.exterior_dock = next_geom.placement.dock;
        scene.foreground_rect_local = geom_cache.foreground_rect_local;
        let is_maximized = next_geom.is_maximized;

        let pending = queue
            .ops
            .lock()
            .map(|mut guard| std::mem::take(&mut *guard))
            .unwrap_or_default();
        let mut had_restore = false;
        let mut had_mutation = false;
        for op in pending {
            match op {
                PendingOp::Clear => {
                    scene.clear();
                    governor.end_scan();
                    had_mutation = true;
                }
                PendingOp::Configure(settings) => {
                    scene.apply_settings(*settings);
                    governor.set_reduced_motion(scene.reduced_motion);
                    let (pr, pg, pb) = scene.skin.primary_rgb();
                    crate::renderer::platform::set_active_frame_accent_rgb(pr, pg, pb);
                    had_mutation = true;
                }
                PendingOp::Event(event, Some(form)) => {
                    if event.effect == SwarmCursorEffect::Scan && !event.remove {
                        let suppressed = scene.reduced_motion && !scene.review_scan;
                        panes.scan_log(format_args!(
                            "request suppressed={suppressed} yielded={yielded}"
                        ));
                    }
                    scene.apply_presented_event(*event, bounds, now, form);
                    had_mutation = true;
                }
                PendingOp::Event(event, None) => {
                    scene.apply_event(*event, bounds, now);
                    had_mutation = true;
                }
                PendingOp::Yield(ack_tx) => {
                    governor.end_scan();
                    // Hide only the window visibility flag while preserving `scene` springs,
                    // velocities, moods, and `surface` pixels in memory so `Restore` never
                    // triggers a spawn pop-in or redraw flash!
                    yielded = true;
                    presented_once = false;
                    prev_demand = MotionDemand::Burst;
                    panes.hide();
                    let hidden = panes.all_hidden();
                    let _ = ack_tx.send(hidden);
                }
                PendingOp::Restore => {
                    yielded = false;
                    had_restore = true;
                }
            }
        }
        if had_mutation || had_restore || motion_just_ready {
            pending_state_change = true;
        }

        if yielded || bounds[2] <= 0 || bounds[3] <= 0 {
            governor.end_scan();
            clock.schedule_hidden(now);
            last_tick = now;
            let q_start = quiescent_since.get_or_insert(now);
            governor.note_idle_pause(now.saturating_duration_since(*q_start));
            panes.hide();
            presented_once = false;
            continue;
        }

        let active_count = scene.cursors.len();
        if active_count == 0 {
            governor.end_scan();
            clock.schedule_hidden(now);
            last_tick = now;
            let q_start = quiescent_since.get_or_insert(now);
            governor.note_idle_pause(now.saturating_duration_since(*q_start));
            pending_state_change = false;
            if was_non_empty {
                // Hidden panes sample nothing. Keep the dirty list so the next
                // visible frame clears just the old ink, even after a long idle.
                was_non_empty = false;
                presented_once = false;
                panes.hide();
            }
            continue;
        }
        // Present immediately on a fresh mutation/decoded clip if at least one burst
        // frame interval has elapsed since the previous present — eliminates up to
        // 160ms of idle-sleep latency while still pacing 200Hz event bursts cleanly.
        // A wake in the middle of a scan must not insert an extra submit
        // just before its deadline. A different activity can still take over.
        let changed = had_mutation || motion_just_ready;
        let scan_wake = changed && scan_owns_frame(&scene);
        if scan_wake && scene.review_scan {
            governor.set_reduced_motion(false);
        }
        if scan_wake && !governor.scan_active() {
            clock.wake_for_scan(&governor, last_present);
        }
        let mutation_ready_to_present = changed
            && !(governor.scan_active() && scan_wake)
            && now.saturating_duration_since(last_present) >= governor.min_burst_interval();
        let need_immediate_present =
            !was_non_empty || had_restore || !presented_once || mutation_ready_to_present;
        if !clock.due() && !need_immediate_present {
            continue;
        }

        if bounds != prev_bounds
            || now.saturating_duration_since(last_dpi_check) >= Duration::from_millis(500)
        {
            cached_dpi =
                unsafe { GetDpiForWindow(if is_desktop_stage { hwnd } else { target_hwnd }) }
                    .max(96);
            last_dpi_check = now;
        }
        let cur_dpi = cached_dpi;

        let raw_dt = now.saturating_duration_since(last_tick).as_secs_f32();
        last_tick = now;
        // On a wake frame from hidden/quiescent/restore, cap `dt` so newly spawned
        // entrance pops, click bursts, and spring glides start smoothly from frame 0
        // instead of jumping 250ms ahead on their very first visible frame.
        let waking_from_idle =
            !was_non_empty || had_restore || prev_demand == MotionDemand::Quiescent;
        let dt = if waking_from_idle {
            raw_dt.min(0.033)
        } else {
            raw_dt
        };
        let local_mouse = query_local_mouse(bounds);
        scene.step_interactive(dt, now, Some(bounds), cur_dpi, is_maximized, local_mouse);

        let active_count = scene.cursors.len();
        if active_count == 0 {
            governor.end_scan();
            clock.schedule_hidden(now);
            pending_state_change = false;
            if was_non_empty {
                was_non_empty = false;
                presented_once = false;
                panes.hide();
            }
            continue;
        }
        was_non_empty = true;
        let personal = scene.cursors.values().any(|c| c.form != BodyForm::Skin);
        let foreground = is_desktop_stage || unsafe { GetForegroundWindow() } == target_hwnd;
        let scanning = scan_owns_frame(&scene);
        governor.set_reduced_motion(scene.reduced_motion && !scanning);
        let mut quality = governor.render_quality(active_count);
        if scanning {
            quality.local_activity |= scene.review_scan;
            governor.prepare_scan(now, &mut quality);
            if governor.prioritize_scan() && scan_priority.is_none() {
                scan_priority = pacing::ScanPriority::acquire();
            }
        } else {
            scan_priority = None;
            governor.end_scan();
        }
        // A cold status can use the existing leader pane immediately. Defer
        // decorative edges until the first timely submit or a different task.
        let status_entry = cold_start && local_status_entry(&scene);
        quality.local_activity |= status_entry;
        let motion_sheet_active =
            personal && foreground && !scene.reduced_motion && governor.tier() != PerfTier::Reduced;
        scene.sprite_cache.motion_enabled = motion_sheet_active;
        let has_non_idle = scene
            .cursors
            .values()
            .any(|c| c.mood != agent_buddy_protocol::skin::SwarmGoopMood::Idle);
        let show_frame = !status_entry
            && !scanning
            && !is_desktop_stage
            && has_non_idle
            && scene.dock_mode != SwarmDockMode::Off;
        let animated_border = show_frame && quality.breathing_border_hz > 0;
        let demand = scene.motion_demand(now, animated_border, motion_sheet_active);
        if scanning {
            clock.schedule_scan(&governor, now);
        } else {
            let interval = governor.target_interval(demand, foreground, scene.reduced_motion);
            clock.schedule_interval(interval, now);
        }

        if !scanning
            && demand == MotionDemand::Quiescent
            && prev_demand == MotionDemand::Quiescent
            && !pending_state_change
            && !motion_just_ready
            && presented_once
            && bounds == prev_bounds
            && !mouse_affects_scene(&scene, local_mouse, prev_mouse, cur_dpi)
            && presentation.ready(now)
        {
            prev_mouse = local_mouse;
            let q_start = quiescent_since.get_or_insert(now);
            governor.note_idle_pause(now.saturating_duration_since(*q_start));
            continue;
        }
        quiescent_since = None;
        prev_demand = demand;
        let frame_work_start = Instant::now();
        let mut structural_rebuild = false;
        let prior_scan = previous_scan
            .take()
            .filter(|_| presented_once && !pending_state_change && bounds == prev_bounds);
        prev_bounds = bounds;
        prev_mouse = local_mouse;

        if surface.width != bounds[2] || surface.height != bounds[3] {
            if let Ok(resized) = DibSurface::new(bounds[2], bounds[3]) {
                surface = resized;
                need_full_clear = true;
                prev_dirty.clear();
                structural_rebuild = true;
            } else {
                continue;
            }
        }

        let width = surface.width;
        let height = surface.height;
        let scales = super::compute_adaptive_scales(
            cur_dpi,
            width,
            height,
            scene.cursor_scale,
            scene.font_scale,
            scene.adaptive_resolution,
            scene.reference_height,
        );
        let target_font_q = (scales.font_scale.clamp(0.58, 4.5) * 20.0).round() as u32;
        if target_font_q != text.scale_q
            && let Ok(rebuilt) = TextRasterizer::new(scales.font_scale)
        {
            text = rebuilt;
            structural_rebuild = true;
        }

        let max_damp = if is_maximized { 0.85 } else { 1.0 };
        let scale = scales.ui_scale * if is_maximized { 0.88 } else { 1.0 };
        let cursor_scale = scales.cursor_scale * max_damp;
        let font_scale = scales.font_scale * if is_maximized { 0.90 } else { 1.0 };
        let eff_lod = scene.effective_lod();
        let show_hud =
            active_count > 0 && matches!(scene.dock_mode, SwarmDockMode::Hud | SwarmDockMode::Feed);
        let show_dock = active_count > 0 && scene.dock_mode == SwarmDockMode::Feed && width >= 1100;
        let dock_w = if show_dock {
            (256.0 * scale).round() as i32
        } else {
            0
        };
        let reserved_right = if show_dock {
            dock_w + (26.0 * scale).round() as i32
        } else {
            0
        };

        // Companion labels are measured by draw_goop_scene_with_context.
        // Avoid cold GDI rasterization of unused classic cursor titles.
        let companion = scene.cursor_style.uses_sdf_companion()
            && scene.skin.body_shape != SwarmBodyShape::ClassicPointer;
        let cursors_vec: Vec<_> = scene.cursors.values().collect();
        let classic = if companion {
            &[][..]
        } else {
            cursors_vec.as_slice()
        };
        let focal_ids =
            (!companion && eff_lod != SwarmCursorLod::Full).then(|| scene.focal_agent_ids(4));
        let mut cursor_styles = Vec::with_capacity(classic.len());
        let mut cursor_titles = Vec::with_capacity(classic.len());
        let mut desired_rects = Vec::with_capacity(classic.len());
        let mut pill_dims = Vec::with_capacity(classic.len());
        let mut detail_widths = Vec::with_capacity(classic.len());

        for &cursor in classic {
            let is_focal = focal_ids
                .as_ref()
                .is_none_or(|set| set.contains(&cursor.agent_id));
            let style = match eff_lod {
                SwarmCursorLod::Full => CursorLodStyle::Full,
                SwarmCursorLod::Compact => {
                    if is_focal {
                        CursorLodStyle::Full
                    } else {
                        CursorLodStyle::Compact
                    }
                }
                SwarmCursorLod::Hive | SwarmCursorLod::Auto => {
                    if is_focal {
                        CursorLodStyle::Full
                    } else {
                        CursorLodStyle::HiveMini
                    }
                }
            };
            let title = format_cursor_title(cursor, style);
            let font_slot = if style == CursorLodStyle::HiveMini {
                FONT_COMPACT
            } else {
                FONT_TITLE
            };
            let tw = text.measure_width(font_slot, &title);
            let dw = if style == CursorLodStyle::Full {
                cursor
                    .detail
                    .as_deref()
                    .map_or(0, |d| text.measure_width(FONT_DETAIL, d))
            } else {
                0
            };
            let (rect, pw, ph) = compute_desired_pill_rect(
                cursor,
                style,
                scale,
                tw,
                dw,
                width,
                height,
                reserved_right,
            );
            cursor_styles.push(style);
            cursor_titles.push(title);
            desired_rects.push(rect);
            pill_dims.push((pw, ph));
            detail_widths.push(dw);
        }

        // 2D fast anti-collision repulsion so 12..32+ parallel agent pills never overlap
        let repel_pad = (6.0 * scale).round() as i32;
        resolve_pill_repulsion(&mut desired_rects, width, height, repel_pad, reserved_right);

        // Pre-measure HUD pill
        let hud_label = if show_hud {
            let prefix = scene
                .hud_title
                .as_deref()
                .or(scene.skin.brand.hud_title.as_deref())
                .unwrap_or("DCC Buddy");
            let lod_tag = match eff_lod {
                SwarmCursorLod::Hive => "HIVE",
                SwarmCursorLod::Compact => "COMPACT",
                _ => "LIVE",
            };
            if let Some(metrics) = scene.metrics_text.as_deref() {
                Some(format!("{prefix}  ·  {metrics}"))
            } else {
                Some(format!(
                    "{prefix}  ·  {} PARALLEL AGENT{}  ·  {lod_tag}",
                    active_count,
                    if active_count == 1 { "" } else { "S" }
                ))
            }
        } else {
            None
        };
        let hud_tw = hud_label
            .as_deref()
            .map_or(0, |label| text.measure_width(FONT_BADGE, label));

        // Between full companion repaints, submit the live laser position
        // through the same patch, visibility and retry path as any other frame.
        let sample = if scanning
            && quality.local_activity
            && governor.scan_interval() < Duration::from_millis(50)
            && companion
            && cursors_vec.len() == 1
            && !show_hud
            && !structural_rebuild
        {
            scan::ScanSample::new(cursors_vec[0], height, cursor_scale, now)
        } else {
            None
        };
        let translated = prior_scan.zip(sample).is_some_and(|(prev, next)| {
            prev.translate(next, surface.pixels_mut(), width, &mut prev_dirty)
        });
        let mut canvas = Canvas::new(width, height, surface.pixels_mut());
        if need_full_clear {
            canvas.clear();
            need_full_clear = false;
        } else if !translated {
            canvas.clear_rects(&prev_dirty);
        }

        // 0. Scenario-colored breathing 4-edge target window border.
        // Work keeps the acting role hue. Observation, handoff, success and failure use
        // Artwork semantic colors, with smooth transitions between scenarios.
        if show_frame {
            let (raw_alpha, wave) = if quality.breathing_border_hz == 0 {
                (crate::renderer::TARGET_FRAME_ALPHA_MIN, 0.5)
            } else {
                let raw_elapsed = session_start.elapsed();
                let elapsed = if quality.breathing_border_hz < 60 {
                    let step = 1.0 / f32::from(quality.breathing_border_hz);
                    let q = (raw_elapsed.as_secs_f32() / step).floor() * step;
                    Duration::from_secs_f32(q)
                } else {
                    raw_elapsed
                };
                let phase = elapsed.as_secs_f32()
                    / crate::renderer::TARGET_FRAME_PULSE_PERIOD.as_secs_f32();
                (
                    crate::renderer::breathing_frame_alpha(elapsed),
                    (phase * std::f32::consts::TAU).cos() * 0.5 + 0.5,
                )
            };
            let outer_alpha = if is_maximized {
                (u16::from(raw_alpha) * 55 / 100) as u8
            } else {
                raw_alpha
            };
            let min_dim = width.min(height) as f32;
            let thickness = if is_maximized {
                ((9.0 * scales.dpi_scale).round() as i32).clamp(8, 16)
            } else {
                let raw_t = (24.0 * scale).min(min_dim * 0.022);
                (raw_t.round() as i32).clamp(8, 36)
            };
            let acting_rgb = semantic_frame_rgb(&scene);
            let target_rgb = [
                f32::from(acting_rgb.0),
                f32::from(acting_rgb.1),
                f32::from(acting_rgb.2),
            ];
            if !border_seeded {
                border_rgb = target_rgb;
                border_seeded = true;
            } else {
                let lerp = exp_smooth(7.5, dt);
                for ch in 0..3 {
                    border_rgb[ch] += (target_rgb[ch] - border_rgb[ch]) * lerp;
                }
            }
            let primary = (
                border_rgb[0].round().clamp(0.0, 255.0) as u8,
                border_rgb[1].round().clamp(0.0, 255.0) as u8,
                border_rgb[2].round().clamp(0.0, 255.0) as u8,
            );
            // Deep harmonized secondary shade derived from the acting agent's own hue
            let secondary = (
                (border_rgb[0] * 0.58).round().clamp(0.0, 255.0) as u8,
                (border_rgb[1] * 0.54).round().clamp(0.0, 255.0) as u8,
                (border_rgb[2] * 0.68).round().clamp(0.0, 255.0) as u8,
            );
            if next_geom.placement.dock.is_some() {
                canvas.draw_breathing_frame_rect(
                    next_geom.placement.target_local(),
                    thickness,
                    outer_alpha,
                    primary,
                    secondary,
                    wave,
                );
            } else {
                canvas.draw_breathing_target_frame(
                    thickness,
                    outer_alpha,
                    primary,
                    secondary,
                    wave,
                );
            }
        }

        // 1. Optional Top-right Swarm Status HUD pill (only when --dock hud|feed is explicitly chosen)
        let mut hud_text_rect = None;
        let mut hud_rect = None;
        let hud_y = (44.0 * scale) as i32;
        let hud_h = (28.0 * scale) as i32;
        if hud_label.is_some() {
            let skin_pr = scene.skin.primary_rgb();
            let pad_x = (14.0 * scale) as i32;
            let dot_space = (16.0 * scale) as i32;
            let hw = hud_tw + pad_x * 2 + dot_space;
            let hx = (width - hw - (22.0 * scale) as i32).max(12);
            hud_rect = Some([hx, hud_y, hw, hud_h]);
            canvas.fill_round_rect(
                hx as f32 + 2.0 * scale,
                hud_y as f32 + 3.0 * scale,
                hw as f32,
                hud_h as f32,
                (hud_h as f32) * 0.5,
                Rgba::new(0, 0, 0, 110),
            );
            canvas.fill_round_rect(
                hx as f32,
                hud_y as f32,
                hw as f32,
                hud_h as f32,
                (hud_h as f32) * 0.5,
                Rgba::new(13, 18, 30, 228),
            );
            canvas.stroke_round_rect(
                hx as f32,
                hud_y as f32,
                hw as f32,
                hud_h as f32,
                (hud_h as f32) * 0.5,
                1.4 * scale,
                Rgba::new(skin_pr.0, skin_pr.1, skin_pr.2, 205),
            );
            let dot_x = hx as f32 + (14.0 * scale);
            let dot_y = hud_y as f32 + (hud_h as f32) * 0.5;
            canvas.fill_circle(
                dot_x,
                dot_y,
                6.0 * scale,
                Rgba::new(skin_pr.0, skin_pr.1, skin_pr.2, 85),
            );
            canvas.fill_circle(
                dot_x,
                dot_y,
                3.6 * scale,
                Rgba::new(skin_pr.0, skin_pr.1, skin_pr.2, 255),
            );
            hud_text_rect = Some([
                hx + pad_x + dot_space - (4.0 * scale) as i32,
                hud_y + (2.0 * scale) as i32,
                hx + hw - (8.0 * scale) as i32,
                hud_y + hud_h - (2.0 * scale) as i32,
            ]);
        }

        // 2. Optional Right-Edge Swarm Command Dock (for 10..32+ Agent Hive telemetry)
        let mut dock_header_rect = None;
        let mut dock_rows: Vec<DockRowText> = Vec::new();
        if show_dock {
            let max_rows = 14usize.min(active_count);
            let row_h = (27.0 * scale).round() as i32;
            let header_h = (28.0 * scale).round() as i32;
            let dock_h = header_h + (max_rows as i32) * row_h + (12.0 * scale).round() as i32;
            let dx = width - dock_w - (18.0 * scale).round() as i32;
            let dy = hud_y + hud_h + (10.0 * scale).round() as i32;
            if dy + dock_h < height - 24 {
                canvas.fill_round_rect(
                    dx as f32 + 2.0 * scale,
                    dy as f32 + 3.0 * scale,
                    dock_w as f32,
                    dock_h as f32,
                    12.0 * scale,
                    Rgba::new(0, 0, 0, 110),
                );
                canvas.fill_round_rect(
                    dx as f32,
                    dy as f32,
                    dock_w as f32,
                    dock_h as f32,
                    12.0 * scale,
                    Rgba::new(12, 17, 29, 218),
                );
                canvas.stroke_round_rect(
                    dx as f32,
                    dy as f32,
                    dock_w as f32,
                    dock_h as f32,
                    12.0 * scale,
                    1.2 * scale,
                    Rgba::new(96, 165, 250, 130),
                );
                dock_header_rect = Some([
                    dx + (12.0 * scale) as i32,
                    dy + (6.0 * scale) as i32,
                    dx + dock_w - (10.0 * scale) as i32,
                    dy + header_h,
                ]);
                for (row_idx, cursor) in scene.cursors.values().take(max_rows).enumerate() {
                    let ry = dy + header_h + (row_idx as i32) * row_h;
                    let (cr, cg, cb) = cursor.rgb;
                    let dot_cx = dx as f32 + 15.0 * scale;
                    let dot_cy = ry as f32 + (row_h as f32) * 0.42;
                    canvas.fill_circle(dot_cx, dot_cy, 4.0 * scale, Rgba::new(cr, cg, cb, 250));
                    // Mini progress bar at bottom of row
                    let bar_x = dx as f32 + 26.0 * scale;
                    let bar_w = dock_w as f32 - 38.0 * scale;
                    let bar_y = ry as f32 + (row_h as f32) - 5.5 * scale;
                    let bar_h = 3.0 * scale;
                    canvas.fill_round_rect(
                        bar_x,
                        bar_y,
                        bar_w,
                        bar_h,
                        1.5 * scale,
                        Rgba::new(255, 255, 255, 32),
                    );
                    let prog = cursor.display_progress.clamp(0.0, 1.0);
                    if prog > 0.01 {
                        canvas.fill_round_rect(
                            bar_x,
                            bar_y,
                            (bar_w * prog).max(bar_h),
                            bar_h,
                            1.5 * scale,
                            Rgba::new(cr, cg, cb, 235),
                        );
                    }
                    let label = match &cursor.verb {
                        Some(v) => format!("{} · {v}", cursor.name),
                        None => cursor.name.clone(),
                    };
                    let pct = format!("{}%", (prog * 100.0).round() as i32);
                    dock_rows.push(DockRowText {
                        label,
                        label_rect: [
                            dx + (25.0 * scale) as i32,
                            ry + (1.0 * scale) as i32,
                            dx + dock_w - (44.0 * scale) as i32,
                            ry + row_h - (6.0 * scale) as i32,
                        ],
                        pct,
                        pct_rect: [
                            dx + dock_w - (42.0 * scale) as i32,
                            ry + (1.0 * scale) as i32,
                            dx + dock_w - (8.0 * scale) as i32,
                            ry + row_h - (6.0 * scale) as i32,
                        ],
                        rgb: cursor.rgb,
                    });
                }
            }
        }

        // 3. Draw cursors: shared Artwork cursor contract mode (`cursor:<role>`),
        //    skin-driven SDF companion mode (default: Voxy), OR classic pointer mode.
        let mut layouts = Vec::with_capacity(active_count);
        if let Some(role_key) = super::cursor_contract::role_key_for_skin_id(&scene.skin.id) {
            draw_contract_cursor_scene(
                &mut canvas,
                &cursors_vec,
                role_key,
                cursor_scale,
                scene.reduced_motion,
            );
        } else if companion && !translated {
            layouts = draw_goop_scene_with_context(
                &mut canvas,
                &cursors_vec,
                &scene.skin,
                &scene.sprite_cache,
                cursor_scale,
                font_scale,
                GoopSceneContext {
                    is_desktop_stage,
                    is_maximized,
                    quality,
                    local_mouse,
                    hud_rect,
                },
                &mut |label| text.measure_width(FONT_COMPACT, label),
            );
        } else if !companion {
            for pass_focal in [false, true] {
                for idx in 0..classic.len() {
                    let style = cursor_styles[idx];
                    let is_top = style == CursorLodStyle::Full;
                    if is_top != pass_focal {
                        continue;
                    }
                    let [px, py, _, _] = desired_rects[idx];
                    let (pw, ph) = pill_dims[idx];
                    let title = std::mem::take(&mut cursor_titles[idx]);
                    layouts.push(draw_swarm_cursor_chrome(
                        &mut canvas,
                        classic[idx],
                        style,
                        scale,
                        title,
                        px,
                        py,
                        pw,
                        ph,
                        detail_widths[idx],
                    ));
                }
            }
        }

        // 4. Composite cached antialiased text onto canvas (0 GDI calls in steady state!)
        if let (Some(label), Some(rect)) = (&hud_label, hud_text_rect) {
            text.draw_into(
                &mut canvas,
                FONT_BADGE,
                label,
                rect,
                Rgba::new(226, 236, 255, 245),
            );
        }
        if let Some(hrect) = dock_header_rect {
            let hdr = format!("SWARM ROSTER  ·  {active_count} ACTIVE");
            text.draw_into(
                &mut canvas,
                FONT_BADGE,
                &hdr,
                hrect,
                Rgba::new(148, 184, 242, 235),
            );
            for row in &dock_rows {
                text.draw_into(
                    &mut canvas,
                    FONT_COMPACT,
                    &row.label,
                    row.label_rect,
                    Rgba::new(236, 242, 255, 238),
                );
                let (r, g, b) = row.rgb;
                text.draw_into(
                    &mut canvas,
                    FONT_COMPACT,
                    &row.pct,
                    row.pct_rect,
                    Rgba::new(
                        r.saturating_add(45),
                        g.saturating_add(45),
                        b.saturating_add(45),
                        240,
                    ),
                );
            }
        }
        let pill_text_rgb = scene.skin.pill_text_rgb();
        for layout in &layouts {
            let title_slot = if layout.compact_font {
                FONT_COMPACT
            } else {
                FONT_TITLE
            };
            let title_rgb = layout.title_color.unwrap_or(pill_text_rgb);
            text.draw_into(
                &mut canvas,
                title_slot,
                &layout.title_text,
                layout.title_rect,
                Rgba::new(
                    title_rgb.0,
                    title_rgb.1,
                    title_rgb.2,
                    (252.0 * layout.opacity) as u8,
                ),
            );
            if let (Some(detail_text), Some(detail_rect)) =
                (&layout.detail_text, layout.detail_rect)
            {
                let dop = layout.opacity * layout.detail_opacity;
                text.draw_into(
                    &mut canvas,
                    FONT_DETAIL,
                    detail_text,
                    detail_rect,
                    Rgba::new(203, 216, 238, (240.0 * dop) as u8),
                );
            }
        }

        if !translated {
            prev_dirty = canvas.take_dirty();
        }

        if !presentation.ready(now) {
            continue;
        }
        let scan = scene.cursors.values().find(|c| c.scan_progress.is_some());
        if let Err(error) = panes.present(
            &surface,
            bounds,
            is_maximized,
            &prev_dirty,
            now,
            need_immediate_present,
            scan.is_some(),
        ) {
            if scan.is_some() {
                panes.scan_log(format_args!("laser visible=false reason=present_failed"));
            }
            tracing::warn!("present companion pixels: {error}");
            if !presentation.failed(now) {
                break;
            }
            continue;
        }
        let submit_work = frame_work_start.elapsed();
        if !translated {
            previous_scan = sample;
        }
        // A review requests fixed compact scan pacing. Keep the profile ceiling
        // and explicit FPS cap. Never backfill frames missed under load.
        if !scene.review_scan {
            governor.record_scan(submit_work);
        }
        let laser = scan.filter(|_| panes.tracing()).and_then(|c| {
            let sample = scan::ScanSample::new(c, height, cursor_scale, now);
            if sample.is_none() {
                panes.scan_log(format_args!("laser visible=false reason=invalid_geometry"));
            }
            sample
        });
        panes.trace_presentation(&surface, bounds, active_count, laser, submit_work);
        presented_once = true;
        cold_start = status_entry && submit_work >= governor.min_burst_interval() * 2;
        pending_state_change = status_entry;
        last_motion_gen = motion_gen;
        last_present = Instant::now();
        presentation = PresentationRetry::default();
        if !structural_rebuild && demand != MotionDemand::Quiescent {
            governor.record_frame(
                frame_work_start.elapsed(),
                last_present,
                demand == MotionDemand::Burst,
            );
        }
        if let Some(ref export_path) = config.export_frame_path
            && last_export.elapsed() >= Duration::from_millis(30)
        {
            last_export = Instant::now();
            write_export_frame(export_path, width as u32, height as u32, surface.pixels());
        }
    }

    drop(panes);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn write_export_frame(path: &std::path::Path, width: u32, height: u32, bgra: &[u8]) {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp_path = std::path::PathBuf::from(tmp);
    let mut buf = Vec::with_capacity(12 + bgra.len());
    buf.extend_from_slice(b"SWMR");
    buf.extend_from_slice(&width.to_le_bytes());
    buf.extend_from_slice(&height.to_le_bytes());
    buf.extend_from_slice(bgra);
    if std::fs::write(&tmp_path, &buf).is_ok() {
        let _ = std::fs::rename(&tmp_path, path);
    }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(-1), // HTTRANSPARENT: 100% click-through
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if panes::group(hwnd) == hwnd {
                unsafe {
                    windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn draw_contract_cursor_scene(
    canvas: &mut Canvas<'_>,
    cursors: &[&super::state::ActiveSwarmCursor],
    role_key: &str,
    cursor_scale: f32,
    scene_reduced_motion: bool,
) {
    use super::cursor_contract::{
        CLICK_POSE_MS, CursorState, bundled_contract, cached_verified_cursor_sprite,
    };
    use agent_buddy_protocol::BuddyGesture;
    use agent_buddy_protocol::skin::{SwarmCursorImpression, SwarmCursorTool};

    let contract = bundled_contract();
    for cursor in cursors {
        let impression = cursor.signal.as_ref().map(|s| s.impression);
        let takeover = matches!(cursor.gesture, Some(BuddyGesture::Takeover));
        let reported_failed = cursor.mood == SwarmGoopMood::Warn
            || matches!(impression, Some(SwarmCursorImpression::Warn));
        let confirmed_done = cursor.mood == SwarmGoopMood::Happy
            || matches!(impression, Some(SwarmCursorImpression::Done));
        let waiting = matches!(impression, Some(SwarmCursorImpression::Wait));

        let raw_state = CursorState::from_runtime(
            cursor.tool,
            cursor.activity,
            impression,
            takeover,
            confirmed_done,
            reported_failed,
            waiting,
        );
        let base_state = CursorState::from_runtime(
            if matches!(cursor.tool, SwarmCursorTool::Click) {
                SwarmCursorTool::Pointer
            } else {
                cursor.tool
            },
            cursor.activity,
            impression,
            takeover,
            confirmed_done,
            reported_failed,
            waiting,
        );
        let click_elapsed_ms = cursor
            .pulse
            .map_or(CLICK_POSE_MS, |p| (p.age_secs * 1000.0).round() as u64);
        let effective_state = raw_state.effective(
            base_state,
            click_elapsed_ms,
            cursor.reduced_motion || scene_reduced_motion,
        );

        let Some(asset) = contract.resolve_asset(role_key, effective_state) else {
            continue;
        };
        let Some(sprite) = cached_verified_cursor_sprite(&asset) else {
            continue;
        };
        canvas.draw_contract_cursor(
            sprite.width,
            sprite.height,
            &sprite.rgba,
            cursor.x as f32,
            cursor.y as f32,
            asset.logical_size,
            asset.logical_anchor,
            cursor_scale,
            cursor.opacity,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use agent_buddy_protocol::skin::SwarmCursorEvent;

    fn event(remove: bool) -> PendingOp {
        let mut ev: SwarmCursorEvent = serde_json::from_str(r#"{"agent_id":"ended"}"#).unwrap();
        ev.remove = remove;
        PendingOp::Event(Box::new(ev), Some(BodyForm::Skin))
    }

    #[test]
    fn scan_startup_only_defers_edges_for_planned_status() {
        let bounds = [0, 0, 1280, 720];
        let now = Instant::now();
        let mut scene = SwarmSceneState::default();
        let mut ev: SwarmCursorEvent =
            serde_json::from_str(r#"{"agent_id":"lead","effect":"assemble"}"#).unwrap();
        scene.apply_planned_event(ev.clone(), bounds, now);
        assert!(local_status_entry(&scene));
        ev.effect = SwarmCursorEffect::Scan;
        scene.apply_planned_event(ev.clone(), bounds, now);
        assert!(local_status_entry(&scene));
        scene.step(0.016, now);
        assert!(scan_owns_frame(&scene));
        scene.reduced_motion = true;
        assert!(!scan_owns_frame(&scene));
        assert!(!local_status_entry(&scene));
        scene.reduced_motion = false;
        ev.agent_id = "other".into();
        ev.effect = SwarmCursorEffect::Pulse;
        scene.apply_planned_event(ev, bounds, now);
        assert!(!scan_owns_frame(&scene));
        assert!(!local_status_entry(&scene));
    }

    #[test]
    fn scan_status_coalescing_preserves_changes_and_boundaries() {
        let mut scan: SwarmCursorEvent =
            serde_json::from_str(r#"{"agent_id":"lead","effect":"scan"}"#).unwrap();
        let planned = Some(BodyForm::Skin);
        let queued = PendingOp::Event(Box::new(scan.clone()), planned);
        assert!(queued.repeats_status(&scan, planned));
        assert!(!queued.repeats_status(&scan, None));
        assert!(!PendingOp::Clear.repeats_status(&scan, planned));
        assert!(!PendingOp::Restore.repeats_status(&scan, planned));
        scan.verb = Some("New capture".into());
        assert!(!queued.repeats_status(&scan, planned));
        scan.effect = SwarmCursorEffect::Assemble;
        let start = PendingOp::Event(Box::new(scan.clone()), planned);
        assert!(start.repeats_status(&scan, planned));
        scan.remove = true;
        assert!(!start.repeats_status(&scan, planned));
    }

    #[test]
    fn desktop_stage_geometry_cache_stays_pinned_when_only_focus_changes() {
        let now = Instant::now();
        let bounds = [-3840, 170, 3840, 2160];
        let lock = DesktopStageLock {
            hmon: HMONITOR(std::ptr::null_mut()),
            monitor_bounds: [-3840, 0, 3840, 2330],
            work_bounds: bounds,
        };
        let initial_geometry = TargetWindowGeometry {
            bounds,
            is_maximized: false,
            placement: super::super::placement::Placement::inside(bounds),
        };
        let mut cache = TargetGeometryCache {
            geom: Some(initial_geometry),
            desktop_lock: Some(lock),
            foreground_rect_local: Some([200, 180, 1200, 900]),
            dwm_checked_at: Some(now - Duration::from_secs(1)),
            ..Default::default()
        };
        let calls = Cell::new(0);
        let refreshed = cache.refresh_desktop_stage_with(
            now,
            |_| {
                calls.set(calls.get() + 1);
                Some((initial_geometry, lock))
            },
            |_| panic!("foreground bounds must not refresh for an unchanged layout"),
        );
        assert_eq!(calls.get(), 1);
        assert_eq!(refreshed.unwrap().bounds, bounds);
        assert_eq!(cache.foreground_rect_local, Some([200, 180, 1200, 900]));
    }

    #[test]
    fn desktop_stage_geometry_cache_refreshes_work_area_and_foreground_local_rect() {
        let now = Instant::now();
        let old_bounds = [-3840, 170, 3840, 2160];
        let new_bounds = [-3840, 120, 2560, 1800];
        let old_lock = DesktopStageLock {
            hmon: HMONITOR(std::ptr::null_mut()),
            monitor_bounds: [-3840, 0, 3840, 2330],
            work_bounds: old_bounds,
        };
        let new_lock = DesktopStageLock {
            work_bounds: new_bounds,
            ..old_lock
        };
        let mut cache = TargetGeometryCache {
            geom: Some(TargetWindowGeometry {
                bounds: old_bounds,
                is_maximized: false,
                placement: super::super::placement::Placement::inside(old_bounds),
            }),
            desktop_lock: Some(old_lock),
            foreground_rect_local: Some([200, 180, 1200, 900]),
            dwm_checked_at: Some(now - Duration::from_secs(1)),
            ..Default::default()
        };
        let refreshed = cache.refresh_desktop_stage_with(
            now,
            |_| {
                Some((
                    TargetWindowGeometry {
                        bounds: new_bounds,
                        is_maximized: false,
                        placement: super::super::placement::Placement::inside(new_bounds),
                    },
                    new_lock,
                ))
            },
            |bounds| Some([40, 60, bounds[2] / 2, bounds[3] / 2]),
        );
        assert_eq!(refreshed.unwrap().bounds, new_bounds);
        assert_eq!(cache.desktop_lock.unwrap().work_bounds, new_bounds);
        assert_eq!(cache.foreground_rect_local, Some([40, 60, 1280, 900]));
    }

    #[test]
    fn desktop_stage_geometry_cache_refreshes_to_primary_after_disconnect() {
        let now = Instant::now();
        let old_bounds = [-3840, 170, 3840, 2160];
        let primary_bounds = [0, 0, 1920, 1040];
        let old_lock = DesktopStageLock {
            hmon: HMONITOR(std::ptr::null_mut()),
            monitor_bounds: [-3840, 0, 3840, 2330],
            work_bounds: old_bounds,
        };
        let primary_lock = DesktopStageLock {
            monitor_bounds: [0, 0, 1920, 1080],
            work_bounds: primary_bounds,
            ..old_lock
        };
        let mut cache = TargetGeometryCache {
            geom: Some(TargetWindowGeometry {
                bounds: old_bounds,
                is_maximized: false,
                placement: super::super::placement::Placement::inside(old_bounds),
            }),
            desktop_lock: Some(old_lock),
            foreground_rect_local: Some([200, 180, 1200, 900]),
            dwm_checked_at: Some(now - Duration::from_secs(1)),
            ..Default::default()
        };
        let refreshed = cache.refresh_desktop_stage_with(
            now,
            |_| {
                Some((
                    TargetWindowGeometry {
                        bounds: primary_bounds,
                        is_maximized: false,
                        placement: super::super::placement::Placement::inside(primary_bounds),
                    },
                    primary_lock,
                ))
            },
            |bounds| Some([20, 30, bounds[2] / 2, bounds[3] / 2]),
        );
        assert_eq!(refreshed.unwrap().bounds, primary_bounds);
        assert_eq!(cache.desktop_lock.unwrap().work_bounds, primary_bounds);
        assert_eq!(cache.foreground_rect_local, Some([20, 30, 960, 520]));
    }

    #[test]
    fn desktop_stage_geometry_cache_throttles_layout_queries() {
        let now = Instant::now();
        let bounds = [0, 0, 1920, 1040];
        let lock = DesktopStageLock {
            hmon: HMONITOR(std::ptr::null_mut()),
            monitor_bounds: [0, 0, 1920, 1080],
            work_bounds: bounds,
        };
        let mut cache = TargetGeometryCache {
            geom: Some(TargetWindowGeometry {
                bounds,
                is_maximized: false,
                placement: super::super::placement::Placement::inside(bounds),
            }),
            desktop_lock: Some(lock),
            dwm_checked_at: Some(now),
            ..Default::default()
        };
        let calls = Cell::new(0);
        let refreshed = cache.refresh_desktop_stage_with(
            now + Duration::from_millis(100),
            |_| {
                calls.set(calls.get() + 1);
                None
            },
            |_| None,
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(refreshed.unwrap().bounds, bounds);
    }

    #[test]
    fn presentation_failure_retries_then_replaces_a_persistently_failed_worker() {
        let now = Instant::now();
        let mut retry = PresentationRetry::default();
        assert!(retry.failed(now));
        assert!(!retry.ready(now));
        assert!(retry.ready(now + Duration::from_millis(100)));
        assert!(retry.failed(now + Duration::from_millis(100)));
        assert!(!retry.failed(now + Duration::from_millis(200)));
        assert!(PresentationRetry::default().ready(now));
    }

    #[test]
    fn begin_yield_preserves_terminal_ops_and_drops_transient_ops() {
        let (ack_tx, _) = mpsc::sync_channel(1);
        let mut ops = vec![
            event(false),                         // stale event: dropped
            event(true),                          // queued removal: preserved
            PendingOp::Clear,                     // last companion left: preserved
            PendingOp::Configure(Box::default()), // replayed next snapshot: dropped
            event(true),                          // second removal: preserved
            PendingOp::Clear,                     // second clear: preserved
        ];
        preserve_terminal_ops_and_replace_with(&mut ops, PendingOp::Yield(ack_tx));

        // Terminal ops survive in original order; transient ops do not.
        assert_eq!(ops.len(), 5);
        assert!(ops[0].is_terminal());
        assert!(matches!(ops[1], PendingOp::Clear));
        assert!(ops[2].is_terminal());
        assert!(matches!(ops[3], PendingOp::Clear));
        assert!(matches!(ops.last().unwrap(), PendingOp::Yield(_)));
    }

    #[test]
    fn begin_yield_preserves_last_companion_clear() {
        // Reproduces the reviewer's case: the only companion on a window leaves
        // while a capture yield starts. The planner queues a single Clear and
        // drops its tracking record, so restore cannot replay it. The Clear
        // must survive begin_yield or the ended companion stays visible.
        let (ack_tx, _) = mpsc::sync_channel(1);
        let mut ops = vec![PendingOp::Clear];
        preserve_terminal_ops_and_replace_with(&mut ops, PendingOp::Yield(ack_tx));

        assert_eq!(ops.len(), 2);
        assert!(matches!(ops[0], PendingOp::Clear));
        assert!(matches!(ops[1], PendingOp::Yield(_)));
    }

    #[test]
    fn compaction_preserves_terminal_ops_when_queue_exceeds_limit() {
        // Reviewer case: the worker falls >4096 ops behind. A plain drain(..2048)
        // would discard a queued removal early in the queue; because the planner
        // has already dropped that agent from its tracked IDs and planned cursors
        // bypass TTL, the ended companion would stay visible. Compaction must
        // keep all terminal ops and only coalesce ordinary updates.
        let mut ops: Vec<PendingOp> = Vec::new();
        ops.push(PendingOp::Clear); // whole-window clear at the front
        ops.push(event(true)); // queued removal at the front
        for _ in 0..4100 {
            ops.push(event(false)); // ordinary updates
        }
        ops.push(event(true)); // late removal
        ops.push(PendingOp::Clear); // late clear
        let before = ops.len();

        compact_queue_preserving_terminal_ops(&mut ops, 2048);

        assert!(before > 4096);
        assert!(ops.len() <= 2052, "ordinary updates must be coalesced");
        // Every terminal op survives, in original relative order.
        let terminal_count = ops.iter().filter(|op| op.is_terminal()).count();
        assert_eq!(terminal_count, 4, "no clear/removal may be dropped");
        assert!(matches!(ops.first().unwrap(), PendingOp::Clear));
        assert!(matches!(ops.last().unwrap(), PendingOp::Clear));
    }

    #[test]
    fn compaction_keeps_newest_ordinary_update_when_terminal_ops_present() {
        // Coalescing keeps the most recent ordinary update so the final visual
        // state wins; terminal ops must not be pushed out by that retention.
        let mut ops: Vec<PendingOp> = Vec::new();
        ops.push(event(true)); // terminal removal first
        for i in 0..4100 {
            let mut ev: SwarmCursorEvent = serde_json::from_str(r#"{"agent_id":"x"}"#).unwrap();
            ev.verb = Some(format!("update-{i}"));
            ops.push(PendingOp::Event(Box::new(ev), None));
        }
        let (ack_tx, _) = mpsc::sync_channel(1);
        ops.push(PendingOp::Yield(ack_tx)); // handshake must survive

        compact_queue_preserving_terminal_ops(&mut ops, 16);

        assert!(ops.iter().any(|op| op.is_terminal()));
        assert!(ops.iter().any(|op| matches!(op, PendingOp::Yield(_))));
        let last_update = ops
            .iter()
            .filter_map(|op| match op {
                PendingOp::Event(ev, _) => ev.verb.as_deref(),
                _ => None,
            })
            .filter(|v| v.starts_with("update-"))
            .max()
            .expect("newest ordinary update retained");
        assert_eq!(last_update, "update-4099");
    }
}
