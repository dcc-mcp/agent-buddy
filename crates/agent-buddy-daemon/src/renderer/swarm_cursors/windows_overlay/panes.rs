//! One render thread and one premultiplied canvas, with compact physical Win32 roots.
mod trace;
use super::*;
use crate::renderer::swarm_cursors::footprint::{self, Patch};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::UI::WindowsAndMessaging::{
    BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, GetPropW, SWP_HIDEWINDOW, SetPropW,
    WINDOW_EX_STYLE,
};
use windows::core::w;

const Z_SYNC_INTERVAL: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PresentedPatch {
    screen_rect: [i32; 4],
    hash: u64,
}

impl PresentedPatch {
    fn same_bitmap(self, other: Self) -> bool {
        self.hash == other.hash && self.screen_rect[2..] == other.screen_rect[2..]
    }

    fn overlap_area(self, other: Self) -> i64 {
        let [ax, ay, aw, ah] = self.screen_rect;
        let [bx, by, bw, bh] = other.screen_rect;
        let ox = (ax + aw).min(bx + bw) - ax.max(bx);
        let oy = (ay + ah).min(by + bh) - ay.max(by);
        if ox > 0 && oy > 0 {
            i64::from(ox) * i64::from(oy)
        } else {
            0
        }
    }

    fn center_l1(self, other: Self) -> i64 {
        let [ax, ay, aw, ah] = self.screen_rect;
        let [bx, by, bw, bh] = other.screen_rect;
        let acx = i64::from(ax) * 2 + i64::from(aw);
        let acy = i64::from(ay) * 2 + i64::from(ah);
        let bcx = i64::from(bx) * 2 + i64::from(bw);
        let bcy = i64::from(by) * 2 + i64::from(bh);
        (acx - bcx).abs() + (acy - bcy).abs()
    }
}

/// Pure slot assignment for disjoint layered patches:
/// - Keeps slot `0` strictly pinned to the group-leader HWND (`handles[0]`).
/// - Preserves exact `(screen_rect, hash)` hits on their existing visible HWND
///   (swapping secondary slots `>= 1` into `1..n` when patch count shrinks) so
///   static regions skip `UpdateLayeredWindow` even when patches appear/disappear
///   earlier in scan order.
/// - Matches moving patches to their closest overlapping active HWND to prevent
///   cross-screen HWND teleportation and RDP tearing.
fn plan_slot_assignment(
    prev_presented: &[Option<PresentedPatch>],
    prev_visible: &[bool],
    incoming: &[PresentedPatch],
) -> (Vec<(usize, usize)>, Vec<usize>) {
    let n = incoming.len();
    let total_slots = prev_presented.len();
    if n == 0 {
        return (Vec::new(), Vec::new());
    }
    let mut swaps: Vec<(usize, usize)> = Vec::new();
    let mut slot_to_in: Vec<Option<usize>> = vec![None; n];
    let mut in_used = vec![false; n];
    let mut sim_pres: Vec<Option<PresentedPatch>> = prev_presented.to_vec();
    let mut sim_vis: Vec<bool> = prev_visible.to_vec();

    // Pass 1a: Exact matches already in 0..n keep their exact slot with 0 swaps.
    for (p_idx, &cur) in incoming.iter().enumerate() {
        if let Some(slot) =
            (0..n).find(|&s| slot_to_in[s].is_none() && sim_vis[s] && sim_pres[s] == Some(cur))
        {
            slot_to_in[slot] = Some(p_idx);
            in_used[p_idx] = true;
        }
    }

    // Pass 1b: Exact matches currently living on secondary HWNDs in n..total_slots
    // swap into an unclaimed secondary slot in 1..n so they avoid UpdateLayeredWindow & SW_HIDE!
    for (p_idx, &cur) in incoming.iter().enumerate() {
        if in_used[p_idx] {
            continue;
        }
        let Some(old_slot) =
            (n.max(1)..total_slots).find(|&s| sim_vis[s] && sim_pres[s] == Some(cur))
        else {
            continue;
        };
        let Some(dst_slot) = (1..n).find(|&s| slot_to_in[s].is_none()) else {
            break;
        };
        sim_pres.swap(dst_slot, old_slot);
        sim_vis.swap(dst_slot, old_slot);
        swaps.push((dst_slot, old_slot));
        slot_to_in[dst_slot] = Some(p_idx);
        in_used[p_idx] = true;
    }

    // A sweep can advance farther than its own height in one frame. Reserve
    // translated bitmaps before an unrelated patch can take their HWND.
    for (idx, &cur) in incoming.iter().enumerate() {
        if in_used[idx] {
            continue;
        }
        if let Some(slot) = (0..n)
            .filter(|&s| {
                slot_to_in[s].is_none()
                    && sim_vis[s]
                    && sim_pres[s].is_some_and(|prev| prev.same_bitmap(cur))
            })
            .min_by_key(|&s| sim_pres[s].unwrap().center_l1(cur))
        {
            slot_to_in[slot] = Some(idx);
            in_used[idx] = true;
        }
    }

    // Pass 2: Match remaining incoming patches to remaining active slots in 0..n by
    // highest overlap area, then shortest center distance (keeps moving companions on the same HWND).
    loop {
        let mut best: Option<(usize, usize, i64, i64)> = None;
        for slot in 0..n {
            if slot_to_in[slot].is_some() || !sim_vis[slot] {
                continue;
            }
            let Some(prev) = sim_pres[slot] else {
                continue;
            };
            for (p_idx, &cur) in incoming.iter().enumerate() {
                if in_used[p_idx] {
                    continue;
                }
                let ov = prev.overlap_area(cur);
                let dist = prev.center_l1(cur);
                let better = match best {
                    None => true,
                    Some((_, _, best_ov, best_dist)) => {
                        ov > best_ov || (ov == best_ov && dist < best_dist)
                    }
                };
                if better {
                    best = Some((slot, p_idx, ov, dist));
                }
            }
        }
        let Some((slot, p_idx, _, _)) = best else {
            break;
        };
        slot_to_in[slot] = Some(p_idx);
        in_used[p_idx] = true;
    }

    // Pass 3: Fill any remaining slots with remaining incoming patches in scan order.
    let mut next_unmatched = 0usize;
    for slot in &mut slot_to_in {
        if slot.is_none() {
            while next_unmatched < n && in_used[next_unmatched] {
                next_unmatched += 1;
            }
            if next_unmatched < n {
                *slot = Some(next_unmatched);
                in_used[next_unmatched] = true;
                next_unmatched += 1;
            }
        }
    }

    let order = slot_to_in.into_iter().map(|idx| idx.unwrap_or(0)).collect();
    (swaps, order)
}

fn hash_patch_pixels(pixels: &[u8], surface_width: usize, p: Patch) -> u64 {
    let pw = p.width().max(0) as usize;
    let ph = p.height().max(0) as usize;
    let mut acc = (u64::from(pw as u32) << 32) | u64::from(ph as u32);
    acc = acc.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xBF58_476D_1CE4_E5B9;
    if pw == 0 || ph == 0 || surface_width == 0 {
        return acc;
    }
    let left = p.left.max(0) as usize;
    let right = (left + pw).min(surface_width);
    let top = p.top.max(0) as usize;
    let height = pixels.len() / (surface_width * 4);
    let bottom = (top + ph).min(height);
    for y in top..bottom {
        let row_start = (y * surface_width + left) * 4;
        let row_end = (y * surface_width + right) * 4;
        let row = &pixels[row_start..row_end];
        let (chunks, tail) = row.as_chunks::<8>();
        for chunk in chunks {
            let word = u64::from_le_bytes(*chunk);
            acc = (acc ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
        if tail.len() >= 4 {
            let word = u64::from(u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]));
            acc = (acc ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }
    acc ^ (acc >> 30)
}

pub(super) struct Panes {
    trace: Option<trace::Trace>,
    inner: PanesInner,
    scanner: footprint::PatchScanner,
}

// A sparse scan animation can momentarily create hundreds of HWNDs.
// Retain a small warm pool and drain only unused secondary slots after
// demand has stayed low, with a per-tick destruction budget.
#[derive(Default)]
struct SparePanes {
    since: Option<Instant>,
}
impl SparePanes {
    fn release_budget(&mut self, allocated: usize, active: usize, now: Instant) -> usize {
        let warm = active.saturating_mul(2).max(12);
        if allocated <= warm {
            self.since = None;
            return 0;
        }
        if now.saturating_duration_since(*self.since.get_or_insert(now))
            < Duration::from_millis(800)
        {
            return 0;
        }
        (allocated - warm).min(8)
    }
}

struct PanesInner {
    spares: SparePanes,
    handles: Vec<HWND>,
    active: usize,
    style: WINDOW_EX_STYLE,
    affinity: windows::Win32::UI::WindowsAndMessaging::WINDOW_DISPLAY_AFFINITY,
    target: HWND,
    last_z_sync: Option<Instant>,
    last_maximized: bool,
    last_bounds: [i32; 4],
    last_foreground: HWND,
    presented: Vec<Option<PresentedPatch>>,
    visible: Vec<bool>,
    // Ephemeral slot indices after assignment, only for traced frames.
    submitted: Option<Vec<(usize, Instant)>>,
}

impl Panes {
    pub(super) fn new(
        first: HWND,
        target: HWND,
        style: WINDOW_EX_STYLE,
        capture_visible: bool,
        review: Option<WindowReview>,
    ) -> Result<Self, String> {
        let mut inner = PanesInner {
            spares: SparePanes::default(),
            handles: vec![first],
            active: 0,
            style,
            target,
            affinity: if capture_visible {
                WDA_NONE
            } else {
                WDA_EXCLUDEFROMCAPTURE
            },
            last_z_sync: None,
            last_maximized: false,
            last_bounds: [0; 4],
            last_foreground: HWND(std::ptr::null_mut()),
            presented: vec![None],
            visible: vec![false],
            submitted: None,
        };
        inner.tag(first)?;
        // Never change display affinity to collect the renderer's own layers.
        let trace = trace::Trace::open(review, target.0 as u64, |key| std::env::var_os(key));
        inner.submitted = trace.as_ref().map(|_| Vec::new());
        Ok(Self {
            trace,
            inner,
            scanner: footprint::PatchScanner::default(),
        })
    }

    pub(super) fn tracing(&self) -> bool {
        self.trace.is_some()
    }

    pub(super) fn set_review_scan(&mut self, enabled: bool) {
        if let Some(trace) = &mut self.trace {
            trace.review_scan = enabled;
        }
    }

    pub(super) fn scan_log(&mut self, event: std::fmt::Arguments<'_>) {
        if let Some(trace) = &mut self.trace {
            trace.scan_log(event);
        }
    }

    pub(super) fn trace_presentation(
        &mut self,
        surface: &DibSurface,
        bounds: [i32; 4],
        count: usize,
        scan: Option<scan::ScanSample>,
        work: Duration,
    ) {
        if let Some(trace) = &mut self.trace {
            trace.record(surface, bounds, count, &self.inner, scan, work);
        }
    }

    pub(super) fn all_hidden(&self) -> bool {
        self.inner
            .handles
            .iter()
            .all(|h| !unsafe { IsWindowVisible(*h).as_bool() })
    }

    pub(super) fn hide(&mut self) {
        for (idx, &h) in self.inner.handles.iter().enumerate() {
            if self.inner.visible[idx] || idx < self.inner.active {
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
        }
        if let Some(trace) = &mut self.trace {
            trace.hide();
        }
        self.inner.active = 0;
        self.inner.last_z_sync = None;
        self.inner.presented.fill(None);
        self.inner.visible.fill(false);
        self.inner.trim_hidden(Instant::now());
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn present(
        &mut self,
        surface: &DibSurface,
        bounds: [i32; 4],
        maximized: bool,
        dirty: &[[i32; 4]],
        now: Instant,
        force_z_sync: bool,
        scanning: bool,
    ) -> Result<(), String> {
        let pixels = surface.pixels();
        let width = surface.width as usize;
        let patches = if scanning {
            self.scanner.scan_laser_in_rects(pixels, width, dirty)
        } else {
            self.scanner.scan_in_rects(pixels, width, dirty)
        };
        self.inner
            .present_patches(surface, bounds, maximized, patches, now, force_z_sync)
    }
}

impl PanesInner {
    fn trim_hidden(&mut self, now: Instant) {
        let budget = self
            .spares
            .release_budget(self.handles.len(), self.active, now);
        for _ in 0..budget {
            let last = self.handles.len() - 1;
            let hwnd = self.handles[last];
            if last == 0
                || last < self.active
                || self.visible[last]
                || self.presented[last].is_some()
                || unsafe { IsWindowVisible(hwnd).as_bool() }
                || unsafe { DestroyWindow(hwnd) }.is_err()
            {
                break;
            }
            self.handles.pop();
            self.visible.pop();
            self.presented.pop();
        }
    }

    fn tag(&self, hwnd: HWND) -> Result<(), String> {
        let group = self.handles[0];
        unsafe {
            SetPropW(hwnd, w!("DCC.Buddy.Compositor"), Some(HANDLE(group.0)))
                .map_err(|e| e.to_string())?;
            if !self.target.0.is_null() {
                SetPropW(
                    hwnd,
                    w!("DCC.Buddy.TargetHwnd"),
                    Some(HANDLE(self.target.0)),
                )
                .map_err(|e| e.to_string())?;
            }
            let _ = SetWindowDisplayAffinity(hwnd, self.affinity);
        }
        Ok(())
    }

    fn present_patches(
        &mut self,
        surface: &DibSurface,
        bounds: [i32; 4],
        maximized: bool,
        patches: &[Patch],
        now: Instant,
        force_z_sync: bool,
    ) -> Result<(), String> {
        while self.handles.len() < patches.len() {
            let class = to_wide(OVERLAY_CLASS);
            let title = to_wide(super::super::OVERLAY_WINDOW_TITLE);
            let h = unsafe {
                CreateWindowExW(
                    self.style,
                    PCWSTR(class.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    Some(GetModuleHandleW(None).map_err(|e| e.to_string())?.into()),
                    None,
                )
            }
            .map_err(|e| e.to_string())?;
            if let Err(error) = self.tag(h) {
                unsafe {
                    let _ = DestroyWindow(h);
                }
                return Err(error);
            }
            self.handles.push(h);
            self.presented.push(None);
            self.visible.push(false);
        }
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let prev_active = self.active;
        let pixels = surface.pixels();
        let surface_w = surface.width as usize;
        let incoming: Vec<PresentedPatch> = patches
            .iter()
            .map(|&p| PresentedPatch {
                screen_rect: [bounds[0] + p.left, bounds[1] + p.top, p.width(), p.height()],
                hash: hash_patch_pixels(pixels, surface_w, p),
            })
            .collect();
        let (swaps, order) = plan_slot_assignment(&self.presented, &self.visible, &incoming);
        for (a, b) in swaps {
            debug_assert!(
                a >= 1 && b >= 1,
                "group-leader slot 0 must never be swapped"
            );
            self.handles.swap(a, b);
            self.presented.swap(a, b);
            self.visible.swap(a, b);
        }

        if let Some(submitted) = &mut self.submitted {
            submitted.clear();
        }
        for (slot, &in_idx) in order.iter().enumerate() {
            let hwnd = self.handles[slot];
            let p = patches[in_idx];
            let cur = incoming[in_idx];
            if self.visible[slot]
                && let Some(prev) = self.presented[slot]
                && prev.same_bitmap(cur)
            {
                // The layered HWND retains its bitmap. A translation needs no
                // new source pixels, even if the host itself moved.
                if prev != cur {
                    unsafe {
                        SetWindowPos(
                            hwnd,
                            None,
                            cur.screen_rect[0],
                            cur.screen_rect[1],
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                        )
                    }
                    .map_err(|e| e.to_string())?;
                    if let Some(submitted) = &mut self.submitted {
                        submitted.push((slot, Instant::now()));
                    }
                    self.presented[slot] = Some(cur);
                }
                continue;
            }
            // UpdateLayeredWindow changes both the *physical HWND rectangle* and
            // its sampled source. No host-sized transparent presentation is committed.
            unsafe {
                UpdateLayeredWindow(
                    hwnd,
                    None,
                    Some(&POINT {
                        x: cur.screen_rect[0],
                        y: cur.screen_rect[1],
                    }),
                    Some(&SIZE {
                        cx: cur.screen_rect[2],
                        cy: cur.screen_rect[3],
                    }),
                    Some(surface.dc),
                    Some(&POINT {
                        x: p.left,
                        y: p.top,
                    }),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                )
            }
            .map_err(|e| e.to_string())?;
            if let Some(submitted) = &mut self.submitted {
                submitted.push((slot, Instant::now()));
            }
            self.presented[slot] = Some(cur);
        }
        // Slot assignment keeps all survivors in the prefix. Retire the
        // old frame's remaining roots in one window-manager transaction.
        if patches.len() < prev_active {
            let retired = patches.len()..prev_active;
            hide_retired(&self.handles[retired.clone()]);
            self.visible[retired.clone()].fill(false);
            self.presented[retired].fill(None);
        }
        self.active = patches.len();
        if self.active > 0 {
            let fg = unsafe { GetForegroundWindow() };
            let first_hidden = unsafe { !IsWindowVisible(self.handles[0]).as_bool() };
            let target_displaced = !self.target.0.is_null()
                && unsafe { GetWindow(self.target, GW_HWNDPREV) }
                    .ok()
                    .is_none_or(|above| {
                        above != self.handles[0] && panes::group(above) != self.handles[0]
                    });
            let z_due = self
                .last_z_sync
                .is_none_or(|t| now.saturating_duration_since(t) >= Z_SYNC_INTERVAL);
            if force_z_sync
                || prev_active == 0
                || self.active != prev_active
                || maximized != self.last_maximized
                || bounds != self.last_bounds
                || fg != self.last_foreground
                || first_hidden
                || target_displaced
                || z_due
            {
                sync_overlay_z_order(self.handles[0], self.target, maximized, true);
                self.last_z_sync = Some(now);
                self.last_maximized = maximized;
                self.last_bounds = bounds;
                self.last_foreground = fg;
            }
            sync_followers(&self.handles[..self.active]).map_err(|e| e.to_string())?;
            self.visible[..self.active].fill(true);
        }
        self.trim_hidden(now);
        Ok(())
    }
}

fn hide_retired(handles: &[HWND]) {
    let flags = SWP_NOMOVE
        | SWP_NOSIZE
        | SWP_NOACTIVATE
        | SWP_NOOWNERZORDER
        | SWP_NOZORDER
        | SWP_HIDEWINDOW;
    let batch = || unsafe {
        let mut batch = BeginDeferWindowPos(handles.len() as i32)?;
        for &hwnd in handles {
            batch = DeferWindowPos(batch, hwnd, None, 0, 0, 0, 0, flags)?;
        }
        EndDeferWindowPos(batch)
    };
    if handles.len() == 1 || batch().is_err() {
        for &hwnd in handles {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

fn sync_followers(handles: &[HWND]) -> windows::core::Result<()> {
    // Moving one link also invalidates its successor's old predecessor check.
    // Leave the correct prefix alone and commit the remaining chain together.
    let Some(first) = handles.windows(2).position(|pair| unsafe {
        !IsWindowVisible(pair[1]).as_bool() || GetWindow(pair[1], GW_HWNDPREV).ok() != Some(pair[0])
    }) else {
        return Ok(());
    };
    let chain = &handles[first..];
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW;
    let batch = || unsafe {
        let mut batch = BeginDeferWindowPos((chain.len() - 1) as i32)?;
        for pair in chain.windows(2) {
            batch = DeferWindowPos(batch, pair[1], Some(pair[0]), 0, 0, 0, 0, flags)?;
        }
        EndDeferWindowPos(batch)
    };
    if chain.len() == 2 || batch().is_err() {
        // A failed DeferWindowPos invalidates its batch. Replay from the anchor.
        for pair in chain.windows(2) {
            unsafe { SetWindowPos(pair[1], Some(pair[0]), 0, 0, 0, 0, flags)? };
        }
    }
    Ok(())
}

pub(super) fn group(hwnd: HWND) -> HWND {
    HWND(unsafe { GetPropW(hwnd, w!("DCC.Buddy.Compositor")) }.0)
}

impl Drop for Panes {
    fn drop(&mut self) {
        if let Some(trace) = &mut self.trace {
            trace.hide();
        }
        for &h in self.inner.handles.iter().skip(1) {
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translated_laser_keeps_its_bitmap_even_when_a_hud_crosses_its_old_position() {
        let laser = PresentedPatch {
            screen_rect: [0, 320, 1920, 20],
            hash: 1,
        };
        let hud = PresentedPatch {
            screen_rect: [42, 50, 70, 40],
            hash: 2,
        };
        let moved = PresentedPatch {
            screen_rect: [0, 620, 1920, 20],
            ..laser
        };
        let changed = PresentedPatch {
            screen_rect: [42, 310, 70, 40],
            hash: 3,
        };
        let (_, order) =
            plan_slot_assignment(&[Some(laser), Some(hud)], &[true, true], &[changed, moved]);
        assert_eq!(order, [1, 0]);
        assert!(laser.same_bitmap(moved));
        assert!(!laser.same_bitmap(PresentedPatch { hash: 3, ..moved }));
        assert!(!laser.same_bitmap(PresentedPatch {
            screen_rect: [0, 620, 1920, 21],
            ..moved
        }));
    }

    #[test]
    fn spike_is_retired_in_bounded_batches_and_new_demand_resets_the_timer() {
        let mut pool = SparePanes::default();
        let t = Instant::now();
        assert_eq!(pool.release_budget(171, 2, t), 0);
        assert_eq!(
            pool.release_budget(171, 2, t + Duration::from_millis(799)),
            0
        );
        assert_eq!(pool.release_budget(171, 2, t + Duration::from_secs(1)), 8);
        assert_eq!(pool.release_budget(163, 120, t + Duration::from_secs(1)), 0);
        assert_eq!(pool.release_budget(163, 1, t + Duration::from_secs(2)), 0);
        assert_eq!(pool.release_budget(13, 1, t + Duration::from_secs(3)), 1);
        assert_eq!(pool.release_budget(12, 0, t + Duration::from_secs(4)), 0);
    }

    #[test]
    fn hash_patch_pixels_is_deterministic_and_sensitive_to_single_pixel_change() {
        let (w, h) = (128usize, 64usize);
        let mut pixels = vec![0u8; w * h * 4];
        for y in 10..27 {
            for x in 15..38 {
                let idx = (y * w + x) * 4;
                pixels[idx] = (x as u8).wrapping_mul(3);
                pixels[idx + 1] = (y as u8).wrapping_mul(5);
                pixels[idx + 2] = 200;
                pixels[idx + 3] = 255;
            }
        }
        let patch = Patch {
            left: 15,
            top: 10,
            right: 38,
            bottom: 27,
        };
        let h1 = hash_patch_pixels(&pixels, w, patch);
        let h2 = hash_patch_pixels(&pixels, w, patch);
        assert_eq!(h1, h2);

        // Mutate a single pixel (odd trailing column inside patch)
        pixels[(20 * w + 37) * 4 + 2] ^= 1;
        assert_ne!(h1, hash_patch_pixels(&pixels, w, patch));

        // Mutate alpha only
        pixels[(20 * w + 37) * 4 + 2] ^= 1;
        pixels[(12 * w + 16) * 4 + 3] = 254;
        assert_ne!(h1, hash_patch_pixels(&pixels, w, patch));
    }

    #[test]
    fn slot_assignment_preserves_static_hwnds_when_patches_insert_or_disappear() {
        let top = PresentedPatch {
            screen_rect: [0, 0, 1920, 16],
            hash: 11,
        };
        let buddy = PresentedPatch {
            screen_rect: [1600, 120, 96, 96],
            hash: 22,
        };
        let bottom = PresentedPatch {
            screen_rect: [0, 1064, 1920, 16],
            hash: 33,
        };
        let island = PresentedPatch {
            screen_rect: [820, 14, 280, 42],
            hash: 44,
        };

        // Frame 1 -> Frame 2: Dynamic Island inserts ahead of `buddy` and `bottom` in scan order.
        let prev_pres = vec![Some(top), Some(buddy), Some(bottom), None];
        let prev_vis = vec![true, true, true, false];
        let incoming = vec![top, island, buddy, bottom];
        let (swaps, order) = plan_slot_assignment(&prev_pres, &prev_vis, &incoming);
        assert!(swaps.is_empty());
        // Existing 3 patches keep their exact slots 0, 1, 2 (0 redundant UpdateLayeredWindow!);
        // new island takes slot 3!
        assert_eq!(order, vec![0, 2, 3, 1]);

        // Frame 2 -> Frame 3: `buddy` moves slightly and `island` disappears (order: [top, buddy_moved, bottom]).
        let buddy_moved = PresentedPatch {
            screen_rect: [1606, 122, 96, 96],
            hash: 222,
        };
        let prev_pres2 = vec![Some(top), Some(buddy), Some(bottom), Some(island)];
        let prev_vis2 = vec![true, true, true, true];
        let incoming2 = vec![top, buddy_moved, bottom];
        let (swaps2, order2) = plan_slot_assignment(&prev_pres2, &prev_vis2, &incoming2);
        assert!(swaps2.is_empty());
        // `top` stays on slot 0, `buddy_moved` stays on slot 1 (same HWND!), `bottom` stays on slot 2 (0 updates!)
        assert_eq!(order2, vec![0, 1, 2]);

        // Frame 3 -> Frame 4: `buddy_moved` disappears, only `top` (slot 0) and `bottom` (slot 2) remain.
        let prev_pres3 = vec![Some(top), Some(buddy_moved), Some(bottom), None];
        let prev_vis3 = vec![true, true, true, false];
        let incoming3 = vec![top, bottom];
        let (swaps3, order3) = plan_slot_assignment(&prev_pres3, &prev_vis3, &incoming3);
        // Slot 2 swaps into slot 1 so `bottom` keeps its visible HWND with 0 UpdateLayeredWindow!
        assert_eq!(swaps3, vec![(1, 2)]);
        assert_eq!(order3, vec![0, 1]);
    }
}
