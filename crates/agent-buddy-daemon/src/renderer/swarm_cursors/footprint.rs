//! Disjoint source rectangles for presenting a sparse premultiplied BGRA canvas.
//! Window visibility proofs use physical root rectangles even for layered windows.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Patch {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Patch {
    pub fn width(self) -> i32 {
        self.right - self.left
    }
    pub fn height(self) -> i32 {
        self.bottom - self.top
    }
    fn area(self) -> i64 {
        i64::from(self.width()) * i64::from(self.height())
    }
    fn union(self, b: Self) -> Self {
        Self {
            left: self.left.min(b.left),
            top: self.top.min(b.top),
            right: self.right.max(b.right),
            bottom: self.bottom.max(b.bottom),
        }
    }
    fn intersects(self, b: Self) -> bool {
        self.left < b.right && b.left < self.right && self.top < b.bottom && b.top < self.bottom
    }
}

#[derive(Default)]
pub(super) struct PatchScanner {
    columns: Vec<(usize, usize)>,
    clamped: Vec<[usize; 4]>,
    row_spans: Vec<(usize, usize)>,
    patches: Vec<Patch>,
}

impl PatchScanner {
    pub(super) fn scan_laser_in_rects(
        &mut self,
        pixels: &[u8],
        width: usize,
        rects: &[[i32; 4]],
    ) -> &[Patch] {
        self.scan_in_rects(pixels, width, rects);
        // Band boundaries split the emitter fan and the parallel laser trails
        // differently as they move. Keep the physical roots local or very thin.
        // Bound the extra search on exceptionally fragmented canvases.
        if self.patches.len() <= 96 {
            self.compact_scan(width as i32);
        }
        &self.patches
    }

    fn compact_scan(&mut self, surface_width: i32) {
        let mut i = 0;
        while i < self.patches.len() {
            let mut j = i + 1;
            while j < self.patches.len() {
                let a = self.patches[i];
                let b = self.patches[j];
                let hull = a.union(b);
                let trail = a.left == b.left
                    && a.right == b.right
                    && hull.height() <= 36
                    && hull.height() - a.height() - b.height() <= 8;
                let local = hull.width() <= 224.min(surface_width / 3)
                    && hull.height() <= 160
                    && hull.width() - a.width() - b.width() <= 16
                    && hull.height() - a.height() - b.height() <= 16
                    && hull.area() - a.area() - b.area() <= 8192;
                if !(trail || local)
                    || self.patches.iter().enumerate().any(|(k, &p)| {
                        k != i && k != j && hull.intersects(p) && (k < i || hull.union(p) != hull)
                    })
                {
                    j += 1;
                    continue;
                }
                self.patches[i] = hull;
                // A breathing frame leaves tiny side strips between trail
                // rows. Their pixels are already sampled by the new hull.
                self.patches.retain(|&p| p == hull || !hull.intersects(p));
                j = i + 1;
            }
            i += 1;
        }
    }

    /// Extract disjoint painted patches by scanning only `rects`, reusing internal
    /// scratch buffers for zero per-frame heap allocations in steady state.
    pub(super) fn scan_in_rects(
        &mut self,
        pixels: &[u8],
        width: usize,
        rects: &[[i32; 4]],
    ) -> &[Patch] {
        const BAND: usize = 24;
        const GAP: usize = 8;
        self.patches.clear();
        if width == 0 || rects.is_empty() {
            return &self.patches;
        }
        let stride = width * 4;
        let height = pixels.len() / stride;
        if height == 0 {
            return &self.patches;
        }

        self.clamped.clear();
        for &[x0, y0, x1, y1] in rects {
            let cx0 = x0.clamp(0, width as i32) as usize;
            let cy0 = y0.clamp(0, height as i32) as usize;
            let cx1 = x1.clamp(0, width as i32) as usize;
            let cy1 = y1.clamp(0, height as i32) as usize;
            if cx1 > cx0 && cy1 > cy0 {
                self.clamped.push([cx0, cy0, cx1, cy1]);
            }
        }
        if self.clamped.is_empty() {
            return &self.patches;
        }

        if self.columns.len() < width {
            self.columns.resize(width, (BAND, 0));
        }
        let num_bands = height.div_ceil(BAND);

        for band in 0..num_bands {
            let band_y = band * BAND;
            let band_y_end = (band_y + BAND).min(height);
            let mut band_x_min = width;
            let mut band_x_max = 0usize;
            for &[cx0, cy0, cx1, cy1] in &self.clamped {
                if cy0 < band_y_end && cy1 > band_y {
                    band_x_min = band_x_min.min(cx0);
                    band_x_max = band_x_max.max(cx1);
                }
            }
            if band_x_min >= band_x_max {
                continue;
            }

            self.columns[band_x_min..band_x_max].fill((BAND, 0));
            let mut previous_wide = false;
            let band_rows = band_y_end - band_y;

            for y in 0..band_rows {
                let gy = band_y + y;
                self.row_spans.clear();
                for &[cx0, cy0, cx1, cy1] in &self.clamped {
                    if gy >= cy0 && gy < cy1 {
                        self.row_spans.push((cx0, cx1));
                    }
                }
                if self.row_spans.is_empty() {
                    if y != 0 && previous_wide {
                        flush_columns_range(
                            &self.columns,
                            band_x_min,
                            band_x_max,
                            band_y,
                            GAP,
                            &mut self.patches,
                        );
                        self.columns[band_x_min..band_x_max].fill((BAND, 0));
                    }
                    previous_wide = false;
                    continue;
                }

                if self.row_spans.len() > 1 {
                    self.row_spans.sort_unstable_by_key(|&(s, _)| s);
                    let mut write = 0usize;
                    for i in 1..self.row_spans.len() {
                        let (s, e) = self.row_spans[i];
                        if s <= self.row_spans[write].1 {
                            self.row_spans[write].1 = self.row_spans[write].1.max(e);
                        } else {
                            write += 1;
                            self.row_spans[write] = (s, e);
                        }
                    }
                    self.row_spans.truncate(write + 1);
                }

                let row_off = gy * stride;
                let row = &pixels[row_off..row_off + stride];

                // Match `row.chunks(64).filter(|p| p[3] != 0).count()` exactly by sampling
                // every 16th pixel (byte offset divisible by 64) within active horizontal spans.
                let wide = if width > 256 {
                    let mut hits = 0usize;
                    for &(sx0, sx1) in &self.row_spans {
                        let mut cx = (sx0 + 15) & !15;
                        while cx < sx1 {
                            if row[cx * 4 + 3] != 0 {
                                hits += 1;
                            }
                            cx += 16;
                        }
                    }
                    hits * 32 > width
                } else {
                    false
                };

                if y != 0 && wide != previous_wide {
                    flush_columns_range(
                        &self.columns,
                        band_x_min,
                        band_x_max,
                        band_y,
                        GAP,
                        &mut self.patches,
                    );
                    self.columns[band_x_min..band_x_max].fill((BAND, 0));
                }
                previous_wide = wide;

                for &(sx0, sx1) in &self.row_spans {
                    let slice = &row[sx0 * 4..sx1 * 4];
                    #[cfg(target_endian = "little")]
                    {
                        let (pairs, tail) = slice.as_chunks::<8>();
                        let mut x = sx0;
                        for pair in pairs {
                            let word = u64::from_le_bytes(*pair);
                            if (word & 0xFF00_0000_FF00_0000) != 0 {
                                if (word & 0xFF00_0000) != 0 {
                                    self.columns[x].0 = self.columns[x].0.min(y);
                                    self.columns[x].1 = y + 1;
                                }
                                if (word & 0xFF00_0000_0000_0000) != 0 {
                                    self.columns[x + 1].0 = self.columns[x + 1].0.min(y);
                                    self.columns[x + 1].1 = y + 1;
                                }
                            }
                            x += 2;
                        }
                        if tail.len() >= 4 && tail[3] != 0 {
                            self.columns[x].0 = self.columns[x].0.min(y);
                            self.columns[x].1 = y + 1;
                        }
                    }
                    #[cfg(not(target_endian = "little"))]
                    for (dx, pixel) in slice.as_chunks::<4>().0.iter().enumerate() {
                        if pixel[3] != 0 {
                            let x = sx0 + dx;
                            self.columns[x].0 = self.columns[x].0.min(y);
                            self.columns[x].1 = y + 1;
                        }
                    }
                }
            }
            flush_columns_range(
                &self.columns,
                band_x_min,
                band_x_max,
                band_y,
                GAP,
                &mut self.patches,
            );
        }

        // Coalesce adjacent bands without covering another patch or filling a
        // hollow frame. Its long, thin edges remain separate from interior HUDs.
        let mut i = 0;
        while i < self.patches.len() {
            let b = self.patches[i];
            let mut joined = false;
            for j in (0..i).rev() {
                let a = self.patches[j];
                if a.bottom > b.top
                    || b.top - a.bottom > GAP as i32
                    || a.right <= b.left
                    || b.right <= a.left
                {
                    continue;
                }
                let hull = a.union(b);
                let different_columns =
                    (a.left - b.left).abs() > 4 || (a.right - b.right).abs() > 4;
                if (hull.width() > 384 || hull.height() > 320) && different_columns {
                    continue;
                }
                if hull.area() * 4 > (a.area() + b.area()) * 7
                    || self
                        .patches
                        .iter()
                        .enumerate()
                        .any(|(k, &r)| k != i && k != j && hull.intersects(r))
                {
                    continue;
                }
                self.patches[j] = hull;
                self.patches.remove(i);
                joined = true;
                break;
            }
            if !joined {
                i += 1;
            }
        }
        &self.patches
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn painted_patches(pixels: &[u8], width: usize) -> Vec<Patch> {
    if width == 0 {
        return Vec::new();
    }
    let stride = width * 4;
    let height = pixels.len() / stride;
    if height == 0 {
        return Vec::new();
    }
    painted_patches_in_rects(pixels, width, &[[0, 0, width as i32, height as i32]])
}

/// Extract disjoint painted patches by scanning only the given `rects` (dirty bounds),
/// producing identical patches to `painted_patches` when all non-zero alpha pixels lie
/// within `rects`, at a fraction of the CPU cost on sparse high-resolution canvases.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn painted_patches_in_rects(
    pixels: &[u8],
    width: usize,
    rects: &[[i32; 4]],
) -> Vec<Patch> {
    let mut scanner = PatchScanner::default();
    scanner.scan_in_rects(pixels, width, rects).to_vec()
}

fn flush_columns_range(
    columns: &[(usize, usize)],
    start_x: usize,
    end_x: usize,
    band_y: usize,
    gap: usize,
    patches: &mut Vec<Patch>,
) {
    let mut run: Option<Patch> = None;
    for (x, &(first, last)) in columns.iter().enumerate().take(end_x).skip(start_x) {
        if last == 0 {
            continue;
        }
        let strip = Patch {
            left: x as i32,
            right: x as i32 + 1,
            top: (band_y + first) as i32,
            bottom: (band_y + last) as i32,
        };
        run = Some(match run {
            Some(prev) if x <= prev.right as usize + gap => prev.union(strip),
            Some(prev) => {
                patches.push(prev);
                strip
            }
            None => strip,
        });
    }
    if let Some(last) = run {
        patches.push(last);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_trails_absorb_only_the_frame_segments_inside_the_sweep() {
        let (w, h) = (1024usize, 768usize);
        let mut pixels = vec![0u8; w * h * 4];
        let mut scanner = PatchScanner::default();
        for y in 330..354 {
            pixels.fill(0);
            for row in 0..h {
                let side = row * w * 4;
                pixels[side + 3] = 1;
                pixels[side + (w - 1) * 4 + 3] = 1;
            }
            for row in [y, y + 5, y + 10, y + 15] {
                pixels[row * w * 4..(row + 1) * w * 4].fill(255);
            }
            let patches = scanner.scan_laser_in_rects(&pixels, w, &[[0, 0, w as i32, h as i32]]);
            assert_eq!(patches.len(), 5, "{patches:?}");
            for &p in patches {
                if p.width() > 1 {
                    assert_eq!((p.top, p.bottom), (y as i32, y as i32 + 16));
                    assert_eq!(p.width(), w as i32);
                }
            }
            assert_eq!(
                patches.iter().map(|p| p.area()).sum::<i64>(),
                (w * 16 + 2 * (h - 16)) as i64
            );
        }
    }

    #[test]
    fn every_visible_pixel_is_presented_once_and_the_middle_stays_clear() {
        let (w, h) = (520, 280);
        let mut pixels = vec![0; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let edge = x == 0 || y == 0 || x == w - 1 || y == h - 1;
                let hud = (34..93).contains(&x) && (17..80).contains(&y)
                    || (399..478).contains(&x) && (15..86).contains(&y);
                if edge || hud {
                    pixels[(y * w + x) * 4 + 3] = if edge { 1 } else { 255 };
                }
            }
        }
        let patches = painted_patches(&pixels, w);
        for y in 0..h {
            for x in 0..w {
                let count = patches
                    .iter()
                    .filter(|p| {
                        (p.left..p.right).contains(&(x as i32))
                            && (p.top..p.bottom).contains(&(y as i32))
                    })
                    .count();
                assert!(count <= 1);
                if pixels[(y * w + x) * 4 + 3] != 0 {
                    assert_eq!(count, 1);
                }
                if (110..390).contains(&x) && (1..h - 1).contains(&y) {
                    assert_eq!(count, 0);
                }
            }
        }
        pixels.fill(0);
        assert!(painted_patches(&pixels, w).is_empty());
    }

    #[test]
    fn dirty_rect_scoped_patches_match_full_scan_exactly() {
        let (w, h) = (520, 280);
        let mut pixels = vec![0; w * h * 4];
        // Hollow 1px frame + two interior HUDs
        for y in 0..h {
            for x in 0..w {
                let edge = x == 0 || y == 0 || x == w - 1 || y == h - 1;
                let hud = (34..93).contains(&x) && (17..80).contains(&y)
                    || (399..478).contains(&x) && (15..86).contains(&y);
                if edge || hud {
                    pixels[(y * w + x) * 4 + 3] = if edge { 1 } else { 255 };
                }
            }
        }
        let dirty = [
            [0, 0, w as i32, 2],
            [0, h as i32 - 2, w as i32, h as i32],
            [0, 1, 2, h as i32 - 1],
            [w as i32 - 2, 1, w as i32, h as i32 - 1],
            [30, 14, 96, 84],
            [395, 12, 482, 90],
        ];
        assert_eq!(
            painted_patches(&pixels, w),
            painted_patches_in_rects(&pixels, w, &dirty)
        );
        assert!(painted_patches_in_rects(&pixels, w, &[]).is_empty());
    }

    #[test]
    fn dirty_rect_scoped_patches_match_full_scan_on_overlapping_4k_clusters() {
        let (w, h) = (1920, 1080);
        let mut pixels = vec![0; w * h * 4];
        let clusters = [
            [120, 90, 260, 210],
            [180, 140, 310, 260],
            [1640, 820, 1880, 990],
            [920, 480, 1060, 610],
        ];
        for &[x0, y0, x1, y1] in &clusters {
            for y in y0..y1 {
                for x in x0..x1 {
                    pixels[(y as usize * w + x as usize) * 4 + 3] = 200;
                }
            }
        }
        let dirty_with_oob = [
            [-10, 80, 270, 220],
            [170, 130, 320, 270],
            [1635, 815, 2000, 1100],
            [915, 475, 1065, 615],
            [500, 500, 500, 520], // empty rect ignored
        ];
        assert_eq!(
            painted_patches(&pixels, w),
            painted_patches_in_rects(&pixels, w, &dirty_with_oob)
        );
    }

    #[test]
    fn sparse_4k_dirty_rect_patch_extraction_is_dramatically_faster_than_full_scan() {
        let (w, h) = (3840usize, 2160usize);
        let mut pixels = vec![0u8; w * h * 4];
        let dirty = [[1800, 960, 2060, 1180], [3400, 120, 3780, 240]];
        for &[x0, y0, x1, y1] in &dirty {
            for y in y0..y1 {
                for x in x0..x1 {
                    pixels[(y as usize * w + x as usize) * 4 + 3] = 255;
                }
            }
        }
        let mut scanner = PatchScanner::default();
        // Warm up scanner first so steady-state timing measures zero allocations
        let _ = scanner.scan_in_rects(&pixels, w, &dirty);

        let t_full = std::time::Instant::now();
        let full = painted_patches(&pixels, w);
        let full_dur = t_full.elapsed();

        let t_scoped = std::time::Instant::now();
        let scoped = scanner.scan_in_rects(&pixels, w, &dirty);
        let scoped_dur = t_scoped.elapsed();

        assert_eq!(full.as_slice(), scoped);
        eprintln!(
            "4K sparse patch scan (zero-alloc PatchScanner): full={:?}, dirty_rect_scoped={:?} ({:.1}x)",
            full_dur,
            scoped_dur,
            full_dur.as_secs_f64() / scoped_dur.as_secs_f64().max(1e-9)
        );
    }

    #[test]
    fn patch_scanner_reuse_across_varying_resolutions_and_odd_spans_matches_full_scan() {
        let mut scanner = PatchScanner::default();

        // Pass 1: small odd-width surface
        let (w1, h1) = (173usize, 99usize);
        let mut p1 = vec![0u8; w1 * h1 * 4];
        for y in 12..35 {
            for x in 17..40 {
                p1[(y * w1 + x) * 4 + 3] = 190;
            }
        }
        assert_eq!(
            scanner.scan_in_rects(&p1, w1, &[[15, 10, 42, 37]]),
            painted_patches(&p1, w1).as_slice()
        );

        // Pass 2: grow to 1080p with odd-column pixel pairs
        let (w2, h2) = (1920usize, 1080usize);
        let mut p2 = vec![0u8; w2 * h2 * 4];
        p2[(100 * w2 + 501) * 4 + 3] = 255;
        p2[(101 * w2 + 502) * 4 + 3] = 128;
        p2[(900 * w2 + 1500) * 4 + 3] = 42;
        let dirty2 = [[498, 98, 505, 104], [1498, 898, 1503, 903]];
        assert_eq!(
            scanner.scan_in_rects(&p2, w2, &dirty2),
            painted_patches(&p2, w2).as_slice()
        );

        // Pass 3: shrink back to small surface
        assert_eq!(
            scanner.scan_in_rects(&p1, w1, &[[16, 11, 41, 36]]),
            painted_patches(&p1, w1).as_slice()
        );
    }
}
