//! High-performance pure-Rust premultiplied-BGRA32 antialiased SDF vector
//! rasterizer for Figma / Swarm-Cursors style parallel agent HUD rendering.
//!
//! Optimized for 16–32+ parallel agents at 60fps:
//! - Dirty-rect partial buffer clear (avoids full 8–33MB `memset` per frame)
//! - Squared-distance early reject before `sqrt` in circle/ring/arc loops
//! - Interior fast-path in `fill_round_rect` (skips `hypot` for non-corner pixels)
//! - Handoff Bezier arcs, workspace zone brackets, and 3-tier LOD (`Full`/`Compact`/`HiveMini`)

use agent_buddy_protocol::skin::{SwarmBurstKind, SwarmCursorTool};

use super::behavior::{CLICK_SECS, ENTER_SECS, PRESS_SECS, PointerCue, press_weight};

use super::state::ActiveSwarmCursor;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn with_alpha_scale(self, scale: f32) -> Self {
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a: (f32::from(self.a) * scale.clamp(0.0, 1.0)).round() as u8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CursorLodStyle {
    /// Full pill + avatar + progress bar + detail toast.
    Full,
    /// Sleek compact pill (avatar + short label + progress bar, no detail toast).
    Compact,
    /// High-density Hive mini-badge (small avatar + tight name + micro progress bar).
    HiveMini,
}

/// Premultiplied BGRA32 surface compatible directly with Win32 `CreateDIBSection`
/// + `UpdateLayeredWindow(AC_SRC_ALPHA)`.
pub(crate) struct Canvas<'a> {
    pub width: i32,
    pub height: i32,
    pub pixels: &'a mut [u8],
    dirty: Vec<[i32; 4]>,
}

#[inline]
fn premul_bgra(color: Rgba) -> [u8; 4] {
    let a = u32::from(color.a);
    [
        ((u32::from(color.b) * a + 127) / 255) as u8,
        ((u32::from(color.g) * a + 127) / 255) as u8,
        ((u32::from(color.r) * a + 127) / 255) as u8,
        color.a,
    ]
}

impl<'a> Canvas<'a> {
    pub fn new(width: i32, height: i32, pixels: &'a mut [u8]) -> Self {
        Self {
            width,
            height,
            pixels,
            dirty: Vec::with_capacity(64),
        }
    }

    pub fn clear(&mut self) {
        self.pixels.fill(0);
        self.dirty.clear();
    }

    /// Zero only the dirty rectangles painted on the previous frame (~6-12x faster
    /// than clearing an entire 1920x1112 or 4K buffer on every 60fps tick).
    pub fn clear_rects(&mut self, rects: &[[i32; 4]]) {
        self.dirty.clear();
        let stride = (self.width as usize) * 4;
        for &[x0, y0, x1, y1] in rects {
            let cx0 = x0.clamp(0, self.width);
            let cx1 = x1.clamp(0, self.width);
            let cy0 = y0.clamp(0, self.height);
            let cy1 = y1.clamp(0, self.height);
            if cx1 <= cx0 || cy1 <= cy0 {
                continue;
            }
            let row_start = (cx0 as usize) * 4;
            let row_end = (cx1 as usize) * 4;
            for y in cy0..cy1 {
                let off = (y as usize) * stride;
                self.pixels[off + row_start..off + row_end].fill(0);
            }
        }
    }

    #[inline]
    pub fn mark_dirty(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let cx0 = (x0 - 2).clamp(0, self.width);
        let cy0 = (y0 - 2).clamp(0, self.height);
        let cx1 = (x1 + 2).clamp(0, self.width);
        let cy1 = (y1 + 2).clamp(0, self.height);
        if cx1 <= cx0 || cy1 <= cy0 {
            return;
        }
        // Coalesce with last rect only when overlapping/adjacent AND the union does
        // not balloon over empty interior space (e.g. hollow 4-edge window borders).
        if let Some(last) = self.dirty.last_mut()
            && cx0 <= last[2] + 8
            && cx1 + 8 >= last[0]
            && cy0 <= last[3] + 8
            && cy1 + 8 >= last[1]
        {
            let ux0 = last[0].min(cx0);
            let uy0 = last[1].min(cy0);
            let ux1 = last[2].max(cx1);
            let uy1 = last[3].max(cy1);
            let area_a = i64::from(last[2] - last[0]) * i64::from(last[3] - last[1]);
            let area_b = i64::from(cx1 - cx0) * i64::from(cy1 - cy0);
            let union_area = i64::from(ux1 - ux0) * i64::from(uy1 - uy0);
            if union_area <= (area_a + area_b) * 2 {
                *last = [ux0, uy0, ux1, uy1];
                return;
            }
        }
        self.dirty.push([cx0, cy0, cx1, cy1]);
    }

    pub fn take_dirty(self) -> Vec<[i32; 4]> {
        self.dirty
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: Rgba, coverage: f32) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height || color.a == 0 {
            return;
        }
        let cov = coverage.clamp(0.0, 1.0);
        let a_u32 = (f32::from(color.a) * cov + 0.5) as u32;
        if a_u32 == 0 {
            return;
        }
        let idx = ((y * self.width + x) * 4) as usize;
        let sb = (u32::from(color.b) * a_u32 + 127) / 255;
        let sg = (u32::from(color.g) * a_u32 + 127) / 255;
        let sr = (u32::from(color.r) * a_u32 + 127) / 255;

        if self.pixels[idx + 3] == 0 {
            self.pixels[idx] = sb as u8;
            self.pixels[idx + 1] = sg as u8;
            self.pixels[idx + 2] = sr as u8;
            self.pixels[idx + 3] = a_u32 as u8;
            return;
        }

        let inv = 255 - a_u32;
        self.pixels[idx] = (sb + (u32::from(self.pixels[idx]) * inv + 127) / 255).min(255) as u8;
        self.pixels[idx + 1] =
            (sg + (u32::from(self.pixels[idx + 1]) * inv + 127) / 255).min(255) as u8;
        self.pixels[idx + 2] =
            (sr + (u32::from(self.pixels[idx + 2]) * inv + 127) / 255).min(255) as u8;
        self.pixels[idx + 3] =
            (a_u32 + (u32::from(self.pixels[idx + 3]) * inv + 127) / 255).min(255) as u8;
    }

    #[inline]
    fn fill_span_premul(&mut self, y: i32, x0: i32, x1_incl: i32, pm: [u8; 4]) {
        if y < 0 || y >= self.height || pm[3] == 0 {
            return;
        }
        let sx0 = x0.max(0);
        let sx1 = x1_incl.min(self.width - 1);
        if sx1 < sx0 {
            return;
        }
        let row_off = (y as usize) * (self.width as usize);
        let span = &mut self.pixels[(row_off + sx0 as usize) * 4..(row_off + sx1 as usize + 1) * 4];
        if pm[3] == 255 {
            for px in span.as_chunks_mut::<4>().0 {
                *px = pm;
            }
            return;
        }
        let sb = u32::from(pm[0]);
        let sg = u32::from(pm[1]);
        let sr = u32::from(pm[2]);
        let sa = u32::from(pm[3]);
        let inv = 255 - sa;
        for px in span.as_chunks_mut::<4>().0 {
            if px[3] == 0 {
                *px = pm;
            } else {
                px[0] = (sb + (u32::from(px[0]) * inv + 127) / 255).min(255) as u8;
                px[1] = (sg + (u32::from(px[1]) * inv + 127) / 255).min(255) as u8;
                px[2] = (sr + (u32::from(px[2]) * inv + 127) / 255).min(255) as u8;
                px[3] = (sa + (u32::from(px[3]) * inv + 127) / 255).min(255) as u8;
            }
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: Rgba) {
        if radius <= 0.0 || color.a == 0 {
            return;
        }
        let max_r = radius + 0.6;
        let max_r2 = max_r * max_r;
        let inner_r = (radius - 0.6).max(0.0);
        let inner_r2 = inner_r * inner_r;
        let min_x = (cx - radius - 1.5).floor() as i32;
        let max_x = (cx + radius + 1.5).ceil() as i32;
        let min_y = (cy - radius - 1.5).floor() as i32;
        let max_y = (cy + radius + 1.5).ceil() as i32;
        self.mark_dirty(min_x, min_y, max_x + 1, max_y + 1);
        let cx0 = min_x.max(0);
        let cx1 = max_x.min(self.width - 1);
        let cy0 = min_y.max(0);
        let cy1 = max_y.min(self.height - 1);
        if cx1 < cx0 || cy1 < cy0 {
            return;
        }
        let pm = premul_bgra(color);
        for y in cy0..=cy1 {
            let dy = (y as f32 + 0.5) - cy;
            let dy2 = dy * dy;
            if dy2 < inner_r2 {
                let span_hw = (inner_r2 - dy2).sqrt();
                let ix0 = ((cx - 0.5 - span_hw).ceil() as i32).max(cx0);
                let ix1 = ((cx - 0.5 + span_hw).floor() as i32).min(cx1);
                if ix0 <= ix1 {
                    self.fill_span_premul(y, ix0, ix1, pm);
                    for x in cx0..ix0 {
                        let dx = (x as f32 + 0.5) - cx;
                        let d2 = dx * dx + dy2;
                        if d2 <= max_r2 {
                            let cov = (0.5 - (d2.sqrt() - radius)).clamp(0.0, 1.0);
                            if cov > 0.0 {
                                self.blend_pixel(x, y, color, cov);
                            }
                        }
                    }
                    for x in (ix1 + 1)..=cx1 {
                        let dx = (x as f32 + 0.5) - cx;
                        let d2 = dx * dx + dy2;
                        if d2 <= max_r2 {
                            let cov = (0.5 - (d2.sqrt() - radius)).clamp(0.0, 1.0);
                            if cov > 0.0 {
                                self.blend_pixel(x, y, color, cov);
                            }
                        }
                    }
                    continue;
                }
            }
            for x in cx0..=cx1 {
                let dx = (x as f32 + 0.5) - cx;
                let d2 = dx * dx + dy2;
                if d2 > max_r2 {
                    continue;
                }
                if d2 <= inner_r2 {
                    self.blend_pixel(x, y, color, 1.0);
                } else {
                    let cov = (0.5 - (d2.sqrt() - radius)).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        self.blend_pixel(x, y, color, cov);
                    }
                }
            }
        }
    }

    pub fn stroke_circle(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, color: Rgba) {
        if radius <= 0.0 || color.a == 0 {
            return;
        }
        let half = thickness * 0.5;
        let outer = radius + half + 0.6;
        let inner = (radius - half - 0.6).max(0.0);
        let outer2 = outer * outer;
        let inner2 = inner * inner;
        let min_x = (cx - outer - 1.0).floor() as i32;
        let max_x = (cx + outer + 1.0).ceil() as i32;
        let min_y = (cy - outer - 1.0).floor() as i32;
        let max_y = (cy + outer + 1.0).ceil() as i32;
        self.mark_dirty(min_x, min_y, max_x + 1, max_y + 1);
        let cx0 = min_x.max(0);
        let cx1 = max_x.min(self.width - 1);
        let cy0 = min_y.max(0);
        let cy1 = max_y.min(self.height - 1);
        if cx1 < cx0 || cy1 < cy0 {
            return;
        }
        for y in cy0..=cy1 {
            let dy = (y as f32 + 0.5) - cy;
            let dy2 = dy * dy;
            if dy2 > outer2 {
                continue;
            }
            let x_out = (outer2 - dy2).sqrt();
            let row_l = ((cx - 0.5 - x_out).floor() as i32).max(cx0);
            let row_r = ((cx - 0.5 + x_out).ceil() as i32).min(cx1);
            if dy2 < inner2 && inner > 1.0 {
                // Skip the hollow interior span completely (O(perimeter) instead of O(area))
                let x_in = (inner2 - dy2).sqrt();
                let hole_l = ((cx - 0.5 - x_in).ceil() as i32).min(row_r + 1);
                let hole_r = ((cx - 0.5 + x_in).floor() as i32).max(row_l - 1);
                for x in row_l..hole_l {
                    let dx = (x as f32 + 0.5) - cx;
                    let d2 = dx * dx + dy2;
                    if d2 <= outer2 && d2 >= inner2 {
                        let dist = (d2.sqrt() - radius).abs() - half;
                        let cov = (0.5 - dist).clamp(0.0, 1.0);
                        if cov > 0.0 {
                            self.blend_pixel(x, y, color, cov);
                        }
                    }
                }
                for x in (hole_r + 1).max(hole_l)..=row_r {
                    let dx = (x as f32 + 0.5) - cx;
                    let d2 = dx * dx + dy2;
                    if d2 <= outer2 && d2 >= inner2 {
                        let dist = (d2.sqrt() - radius).abs() - half;
                        let cov = (0.5 - dist).clamp(0.0, 1.0);
                        if cov > 0.0 {
                            self.blend_pixel(x, y, color, cov);
                        }
                    }
                }
            } else {
                for x in row_l..=row_r {
                    let dx = (x as f32 + 0.5) - cx;
                    let d2 = dx * dx + dy2;
                    if d2 > outer2 || d2 < inner2 {
                        continue;
                    }
                    let dist = (d2.sqrt() - radius).abs() - half;
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        self.blend_pixel(x, y, color, cov);
                    }
                }
            }
        }
    }

    /// Antialiased circular progress arc starting at 12 o'clock clockwise (`fraction` in 0..=1).
    pub fn stroke_progress_arc(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        thickness: f32,
        fraction: f32,
        color: Rgba,
    ) {
        let frac = fraction.clamp(0.0, 1.0);
        if frac <= 0.005 || color.a == 0 {
            return;
        }
        let sweep = frac * std::f32::consts::TAU;
        let half = thickness * 0.5;
        let outer = radius + half + 0.6;
        let inner = (radius - half - 0.6).max(0.0);
        let outer2 = outer * outer;
        let inner2 = inner * inner;
        let min_x = (cx - outer - 1.0).floor() as i32;
        let max_x = (cx + outer + 1.0).ceil() as i32;
        let min_y = (cy - outer - 1.0).floor() as i32;
        let max_y = (cy + outer + 1.0).ceil() as i32;
        self.mark_dirty(min_x, min_y, max_x + 1, max_y + 1);
        for y in min_y.max(0)..=max_y.min(self.height - 1) {
            let dy = (y as f32 + 0.5) - cy;
            let dy2 = dy * dy;
            for x in min_x.max(0)..=max_x.min(self.width - 1) {
                let dx = (x as f32 + 0.5) - cx;
                let d2 = dx * dx + dy2;
                if d2 > outer2 || d2 < inner2 {
                    continue;
                }
                let dist = (d2.sqrt() - radius).abs() - half;
                let ring_cov = (0.5 - dist).clamp(0.0, 1.0);
                if ring_cov <= 0.0 {
                    continue;
                }
                let mut angle = dx.atan2(-dy);
                if angle < 0.0 {
                    angle += std::f32::consts::TAU;
                }
                if angle <= sweep {
                    self.blend_pixel(x, y, color, ring_cov);
                }
            }
        }
    }

    pub fn fill_round_rect(&mut self, x0: f32, y0: f32, w: f32, h: f32, radius: f32, color: Rgba) {
        if w <= 0.0 || h <= 0.0 || color.a == 0 {
            return;
        }
        let r = radius.min(w * 0.5).min(h * 0.5);
        let cx = x0 + w * 0.5;
        let cy = y0 + h * 0.5;
        let bx = w * 0.5 - r;
        let by = h * 0.5 - r;
        let min_x = (x0 - 1.5).floor() as i32;
        let max_x = (x0 + w + 1.5).ceil() as i32;
        let min_y = (y0 - 1.5).floor() as i32;
        let max_y = (y0 + h + 1.5).ceil() as i32;
        self.mark_dirty(min_x, min_y, max_x + 1, max_y + 1);
        let cx0 = min_x.max(0);
        let cx1 = max_x.min(self.width - 1);
        let cy0 = min_y.max(0);
        let cy1 = max_y.min(self.height - 1);
        if cx1 < cx0 || cy1 < cy0 {
            return;
        }
        let r_inner = r - 0.6;
        let r_outer2 = (r + 0.6) * (r + 0.6);
        let r_inner2 = if r_inner > 0.0 {
            r_inner * r_inner
        } else {
            0.0
        };
        let span_lim = 0.0f32.min(r_inner);
        let pm = premul_bgra(color);

        for y in cy0..=cy1 {
            let py = (y as f32 + 0.5 - cy).abs() - by;
            if py <= 0.0 {
                // Interior flat band: span-fill central pixels with zero per-pixel SDF math
                let flat_half = bx + span_lim;
                let ix0 = ((cx - 0.5 - flat_half).ceil() as i32).max(cx0);
                let ix1 = ((cx - 0.5 + flat_half).floor() as i32).min(cx1);
                if ix0 <= ix1 {
                    let row_pm = if py <= span_lim {
                        pm
                    } else {
                        let cov = (0.5 - (py - r)).clamp(0.0, 1.0);
                        premul_bgra(color.with_alpha_scale(cov))
                    };
                    self.fill_span_premul(y, ix0, ix1, row_pm);
                    for x in cx0..ix0 {
                        let px = (x as f32 + 0.5 - cx).abs() - bx;
                        let cov = if px <= 0.0 {
                            (0.5 - (px.max(py) - r)).clamp(0.0, 1.0)
                        } else if px <= r + 0.6 {
                            (0.5 - (px - r)).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        if cov > 0.0 {
                            self.blend_pixel(x, y, color, cov);
                        }
                    }
                    for x in (ix1 + 1)..=cx1 {
                        let px = (x as f32 + 0.5 - cx).abs() - bx;
                        let cov = if px <= 0.0 {
                            (0.5 - (px.max(py) - r)).clamp(0.0, 1.0)
                        } else if px <= r + 0.6 {
                            (0.5 - (px - r)).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        if cov > 0.0 {
                            self.blend_pixel(x, y, color, cov);
                        }
                    }
                    continue;
                }
            }
            for x in cx0..=cx1 {
                let px = (x as f32 + 0.5 - cx).abs() - bx;
                if px <= 0.0 && py <= 0.0 {
                    let interior = px.max(py) - r;
                    if interior <= -0.6 {
                        self.blend_pixel(x, y, color, 1.0);
                    } else {
                        let cov = (0.5 - interior).clamp(0.0, 1.0);
                        if cov > 0.0 {
                            self.blend_pixel(x, y, color, cov);
                        }
                    }
                    continue;
                }
                let qx = px.max(0.0);
                let qy = py.max(0.0);
                let d2 = qx * qx + qy * qy;
                if d2 > r_outer2 {
                    continue;
                }
                let dist = if r_inner > 0.0 && d2 < r_inner2 {
                    -1.0
                } else {
                    d2.sqrt() - r
                };
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, color, cov);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stroke_round_rect(
        &mut self,
        x0: f32,
        y0: f32,
        w: f32,
        h: f32,
        radius: f32,
        thickness: f32,
        color: Rgba,
    ) {
        if w <= 0.0 || h <= 0.0 || color.a == 0 {
            return;
        }
        let r = radius.min(w * 0.5).min(h * 0.5);
        let half = thickness * 0.5;
        let cx = x0 + w * 0.5;
        let cy = y0 + h * 0.5;
        let bx = w * 0.5 - r;
        let by = h * 0.5 - r;
        let min_x = (x0 - half - 1.5).floor() as i32;
        let max_x = (x0 + w + half + 1.5).ceil() as i32;
        let min_y = (y0 - half - 1.5).floor() as i32;
        let max_y = (y0 + h + half + 1.5).ceil() as i32;
        self.mark_dirty(min_x, min_y, max_x + 1, max_y + 1);
        let cx0 = min_x.max(0);
        let cx1 = max_x.min(self.width - 1);
        let cy0 = min_y.max(0);
        let cy1 = max_y.min(self.height - 1);
        if cx1 < cx0 || cy1 < cy0 {
            return;
        }
        let skip_inner = half + 1.0;
        let inner_x_half = bx + (r - skip_inner);
        let has_hole = inner_x_half > 0.0;
        let hole_x0 = ((cx - 0.5 - inner_x_half.max(0.0)).ceil() as i32).max(cx0);
        let hole_x1 = ((cx - 0.5 + inner_x_half.max(0.0)).floor() as i32).min(cx1);
        let flat_x0 = ((cx - 0.5 - bx).ceil() as i32).max(cx0);
        let flat_x1 = ((cx - 0.5 + bx).floor() as i32).min(cx1);

        for y in cy0..=cy1 {
            let py = (y as f32 + 0.5 - cy).abs() - by;
            if has_hole && py <= 0.0 && py < r - skip_inner && hole_x0 <= hole_x1 {
                // Middle rows: completely skip the hollow interior span (O(perimeter)!)
                for x in cx0..hole_x0 {
                    let px = (x as f32 + 0.5 - cx).abs() - bx;
                    let qx = px.max(0.0);
                    let qy = py.max(0.0);
                    let sdf = (qx * qx + qy * qy).sqrt() + px.max(py).min(0.0) - r;
                    let dist = sdf.abs() - half;
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        self.blend_pixel(x, y, color, cov);
                    }
                }
                for x in (hole_x1 + 1)..=cx1 {
                    let px = (x as f32 + 0.5 - cx).abs() - bx;
                    let qx = px.max(0.0);
                    let qy = py.max(0.0);
                    let sdf = (qx * qx + qy * qy).sqrt() + px.max(py).min(0.0) - r;
                    let dist = sdf.abs() - half;
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        self.blend_pixel(x, y, color, cov);
                    }
                }
                continue;
            }
            if py >= 0.0 && flat_x0 <= flat_x1 {
                // Top/bottom straight border spans have constant coverage across `[flat_x0..=flat_x1]`
                let flat_dist = (py - r).abs() - half;
                let flat_cov = (0.5 - flat_dist).clamp(0.0, 1.0);
                if flat_cov > 0.0 {
                    let pm = premul_bgra(color.with_alpha_scale(flat_cov));
                    self.fill_span_premul(y, flat_x0, flat_x1, pm);
                }
                for x in cx0..flat_x0 {
                    let px = (x as f32 + 0.5 - cx).abs() - bx;
                    let qx = px.max(0.0);
                    let qy = py.max(0.0);
                    let sdf = (qx * qx + qy * qy).sqrt() + px.max(py).min(0.0) - r;
                    let dist = sdf.abs() - half;
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        self.blend_pixel(x, y, color, cov);
                    }
                }
                for x in (flat_x1 + 1)..=cx1 {
                    let px = (x as f32 + 0.5 - cx).abs() - bx;
                    let qx = px.max(0.0);
                    let qy = py.max(0.0);
                    let sdf = (qx * qx + qy * qy).sqrt() + px.max(py).min(0.0) - r;
                    let dist = sdf.abs() - half;
                    let cov = (0.5 - dist).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        self.blend_pixel(x, y, color, cov);
                    }
                }
                continue;
            }
            for x in cx0..=cx1 {
                let px = (x as f32 + 0.5 - cx).abs() - bx;
                if px < -skip_inner && py < -skip_inner {
                    continue;
                }
                let qx = px.max(0.0);
                let qy = py.max(0.0);
                let sdf = (qx * qx + qy * qy).sqrt() + px.max(py).min(0.0) - r;
                let dist = sdf.abs() - half;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, color, cov);
                }
            }
        }
    }

    pub fn draw_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, color: Rgba) {
        if color.a == 0 {
            return;
        }
        let half = thickness * 0.5;
        let reach = half + 0.6;
        let pad = half + 1.5;
        let min_x = (x0.min(x1) - pad).floor() as i32;
        let max_x = (x0.max(x1) + pad).ceil() as i32;
        let min_y = (y0.min(y1) - pad).floor() as i32;
        let max_y = (y0.max(y1) + pad).ceil() as i32;
        self.mark_dirty(min_x, min_y, max_x + 1, max_y + 1);
        let cx0 = min_x.max(0);
        let cx1 = max_x.min(self.width - 1);
        let cy0 = min_y.max(0);
        let cy1 = max_y.min(self.height - 1);
        if cx1 < cx0 || cy1 < cy0 {
            return;
        }
        let dx = x1 - x0;
        let dy = y1 - y0;
        // Long horizontal strokes (especially the scan core, halo and trails)
        // have constant coverage per row between their round end caps.
        if dy == 0.0 && dx.abs() >= 64.0 {
            let left = x0.min(x1);
            let right = x0.max(x1);
            let start = ((left - 0.5).ceil() as i32).clamp(cx0, cx1 + 1);
            let end = ((right + 0.5).floor() as i32).clamp(cx0, cx1 + 1);
            for y in cy0..=cy1 {
                let distance = (y as f32 + 0.5 - y0).abs();
                let coverage = (0.5 - (distance - half)).clamp(0.0, 1.0);
                let a = (f32::from(color.a) * coverage + 0.5) as u8;
                if a == 0 {
                    continue;
                }
                self.fill_span_premul(y, start, end - 1, premul_bgra(Rgba { a, ..color }));
                for x in (cx0..start).chain(end..=cx1) {
                    let px = x as f32 + 0.5;
                    let ex = px - px.clamp(left, right);
                    let d = (ex * ex + distance * distance).sqrt();
                    self.blend_pixel(x, y, color, 0.5 - (d - half));
                }
            }
            return;
        }
        let len_sq = (dx * dx + dy * dy).max(1e-5);
        let inv_len_sq = 1.0 / len_sq;
        let max_d2 = reach * reach;
        // For non-horizontal lines, tighten the horizontal scan window per scanline
        // to the exact capsule cross-section, turning O(dx * dy) into O(len * thickness)!
        let abs_dy = dy.abs();
        let narrow_scan = abs_dy > 1.5 && dx.abs() > 8.0;
        let (inv_dy, x_pad) = if narrow_scan {
            let len = len_sq.sqrt();
            (1.0 / dy, (reach * len / abs_dy).max(reach) + 1.5)
        } else {
            (0.0, 0.0)
        };
        for y in cy0..=cy1 {
            let py = y as f32 + 0.5;
            let (rx0, rx1) = if narrow_scan {
                let t_line = ((py - y0) * inv_dy).clamp(0.0, 1.0);
                let xc = x0 + t_line * dx;
                (
                    ((xc - x_pad).floor() as i32).max(cx0),
                    ((xc + x_pad).ceil() as i32).min(cx1),
                )
            } else {
                (cx0, cx1)
            };
            let py_y0_dy = (py - y0) * dy;
            for x in rx0..=rx1 {
                let px = x as f32 + 0.5;
                let t = (((px - x0) * dx + py_y0_dy) * inv_len_sq).clamp(0.0, 1.0);
                let ex = px - (x0 + t * dx);
                let ey = py - (y0 + t * dy);
                let d2 = ex * ex + ey * ey;
                if d2 > max_d2 {
                    continue;
                }
                let cov = (0.5 - (d2.sqrt() - half)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, color, cov);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_dashed_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        thickness: f32,
        dash: f32,
        gap: f32,
        color: Rgba,
    ) {
        let total = (x1 - x0).hypot(y1 - y0);
        if total < 1.0 {
            return;
        }
        let step = (dash + gap).max(2.0);
        let ux = (x1 - x0) / total;
        let uy = (y1 - y0) / total;
        let mut d = 0.0;
        while d < total {
            let seg_end = (d + dash).min(total);
            self.draw_line(
                x0 + ux * d,
                y0 + uy * d,
                x0 + ux * seg_end,
                y0 + uy * seg_end,
                thickness,
                color,
            );
            d += step;
        }
    }

    /// Softly breathing 4-edge inner-glow target window border dynamically colored
    /// by the active companion skin (`primary` ↔ `secondary`), matching the classic
    /// `dcc-cua` control frame with quadratic inward falloff and zero interior cost.
    pub fn draw_breathing_target_frame(
        &mut self,
        thickness: i32,
        outer_alpha: u8,
        primary: (u8, u8, u8),
        secondary: (u8, u8, u8),
        wave: f32,
    ) {
        self.draw_breathing_frame_rect(
            [0, 0, self.width, self.height],
            thickness,
            outer_alpha,
            primary,
            secondary,
            wave,
        );
    }

    pub fn draw_breathing_frame_rect(
        &mut self,
        rect: [i32; 4],
        thickness: i32,
        outer_alpha: u8,
        primary: (u8, u8, u8),
        secondary: (u8, u8, u8),
        wave: f32,
    ) {
        let [left, top, w, h] = rect;
        if w < 16 || h < 16 || thickness <= 1 || outer_alpha == 0 {
            return;
        }
        let thick = thickness.min(w / 4).min(h / 4).max(2);
        let thick_f = thick as f32;
        let max_a = f32::from(outer_alpha);
        let w_f = (w - 1).max(1) as f32;
        let h_f = (h - 1).max(1) as f32;

        // Mark only the 4 thin edge bands dirty so interior pixels stay zero-cost!
        self.mark_dirty(left, top, left + w, top + thick);
        self.mark_dirty(left, top + h - thick, left + w, top + h);
        self.mark_dirty(left, top + thick, left + thick, top + h - thick);
        self.mark_dirty(left + w - thick, top + thick, left + w, top + h - thick);

        let pr = f32::from(primary.0);
        let pg = f32::from(primary.1);
        let pb = f32::from(primary.2);
        let dr = f32::from(secondary.0) - pr;
        let dg = f32::from(secondary.1) - pg;
        let db = f32::from(secondary.2) - pb;
        let wave_bias = (wave.clamp(0.0, 1.0) - 0.5) * 0.28;
        let inv_2w = 0.5 / w_f;
        let inv_2h = 0.5 / h_f;

        let mut alpha_lut = [0u8; 64];
        let lut_len = (thick as usize).min(alpha_lut.len());
        for (d, slot) in alpha_lut.iter_mut().enumerate().take(lut_len) {
            let frac = (1.0 - (d as f32) / thick_f).clamp(0.0, 1.0);
            let mut a = max_a * frac * frac;
            if d < 2 {
                a = a.max((max_a * 1.65).min(235.0));
            }
            if a > 1.0 {
                *slot = a.clamp(0.0, 255.0) as u8;
            }
        }
        let edge_alpha = |dist_edge: i32| -> u8 {
            if let Some(&cached) = alpha_lut.get(dist_edge as usize) {
                return cached;
            }
            let frac = (1.0 - (dist_edge as f32) / thick_f).clamp(0.0, 1.0);
            let a = max_a * frac * frac;
            if a <= 1.0 {
                0
            } else {
                a.clamp(0.0, 255.0) as u8
            }
        };

        let paint_px = |canvas: &mut Self, x: i32, y: i32, dist_edge: i32| {
            let gx = left + x;
            let gy = top + y;
            if gx < 0 || gy < 0 || gx >= canvas.width || gy >= canvas.height {
                return;
            }
            let a = edge_alpha(dist_edge);
            if a == 0 {
                return;
            }
            // Smooth diagonal skin gradient (`primary` top-left ↔ `secondary` bottom-right) gently breathing
            let diag = (x as f32) * inv_2w + (y as f32) * inv_2h;
            let mix_t = (diag + wave_bias).clamp(0.0, 1.0);
            let r = (pr + dr * mix_t).clamp(0.0, 255.0) as u32;
            let g = (pg + dg * mix_t).clamp(0.0, 255.0) as u32;
            let b = (pb + db * mix_t).clamp(0.0, 255.0) as u32;
            let a_u32 = u32::from(a);
            let sb = (b * a_u32 + 127) / 255;
            let sg = (g * a_u32 + 127) / 255;
            let sr = (r * a_u32 + 127) / 255;
            let idx = ((gy * canvas.width + gx) * 4) as usize;
            if canvas.pixels[idx + 3] == 0 {
                canvas.pixels[idx] = sb as u8;
                canvas.pixels[idx + 1] = sg as u8;
                canvas.pixels[idx + 2] = sr as u8;
                canvas.pixels[idx + 3] = a;
            } else {
                let inv = 255 - a_u32;
                canvas.pixels[idx] =
                    (sb + (u32::from(canvas.pixels[idx]) * inv + 127) / 255).min(255) as u8;
                canvas.pixels[idx + 1] =
                    (sg + (u32::from(canvas.pixels[idx + 1]) * inv + 127) / 255).min(255) as u8;
                canvas.pixels[idx + 2] =
                    (sr + (u32::from(canvas.pixels[idx + 2]) * inv + 127) / 255).min(255) as u8;
                canvas.pixels[idx + 3] =
                    (a_u32 + (u32::from(canvas.pixels[idx + 3]) * inv + 127) / 255).min(255) as u8;
            }
        };

        // Top & bottom horizontal bands (full width)
        for y in 0..thick {
            for x in 0..w {
                let d = y.min(x).min(w - 1 - x);
                paint_px(self, x, y, d);
            }
        }
        for y in (h - thick)..h {
            let dy = h - 1 - y;
            for x in 0..w {
                let d = dy.min(x).min(w - 1 - x);
                paint_px(self, x, y, d);
            }
        }
        // Left & right vertical bands (between top and bottom bands — zero overdraw!)
        for y in thick..(h - thick) {
            for x in 0..thick {
                paint_px(self, x, y, x);
            }
            for x in (w - thick)..w {
                paint_px(self, x, y, w - 1 - x);
            }
        }
    }

    /// Hollow contact marks. The four anchors move outside a known control,
    /// independent of its area. No full-window paths or interior fills.
    pub fn draw_contact(
        &mut self,
        point: [f32; 2],
        rect: Option<[f32; 4]>,
        age: f32,
        kind: SwarmBurstKind,
        color: Rgba,
        scale: f32,
    ) {
        if kind == SwarmBurstKind::None || age >= CLICK_SECS {
            return;
        }
        let release = ((age - PRESS_SECS) / ENTER_SECS).clamp(0.0, 1.0);
        let spread = 1.0 - (1.0 - release).powi(3);
        let color = color.with_alpha_scale(1.0 - release * release);
        let ink = Rgba::new(16, 37, 68, color.a);
        let [x, y, w, h] = rect.unwrap_or([point[0], point[1], 0.0, 0.0]);
        let gap = if rect.is_some() { 6.0 } else { 9.0 };
        let d = (gap - 2.0 * press_weight(age) + 6.0 * spread) * scale;
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let px = x + if sx > 0.0 { w } else { 0.0 } + sx * d;
            let py = y + if sy > 0.0 { h } else { 0.0 } + sy * d;
            let margin = 8.0 * scale;
            if !(-margin..=self.width as f32 + margin).contains(&px)
                || !(-margin..=self.height as f32 + margin).contains(&py)
            {
                continue;
            }
            let size = (2.0 - release) * scale;
            for (tint, extra) in [(ink, 1.5 * scale), (color, 0.0)] {
                let stroke = 1.65 * scale + extra;
                match kind {
                    SwarmBurstKind::Rings if rect.is_none() => {
                        self.stroke_circle(x, y, d * 1.35, stroke, tint);
                    }
                    SwarmBurstKind::Rings | SwarmBurstKind::Sparks => {
                        self.draw_line(
                            px,
                            py,
                            px + sx * size * 1.7,
                            py + sy * size * 1.7,
                            stroke,
                            tint,
                        );
                    }
                    SwarmBurstKind::Voxels => {
                        let half = size + extra * 0.5;
                        self.fill_round_rect(
                            px - half,
                            py - half,
                            half * 2.0,
                            half * 2.0,
                            scale,
                            tint,
                        );
                    }
                    SwarmBurstKind::Stars => {
                        self.draw_four_point_star(px, py, size * 1.5, stroke, tint)
                    }
                    SwarmBurstKind::None => {}
                }
            }
            if kind == SwarmBurstKind::Rings && rect.is_none() {
                break;
            }
        }
    }

    /// A small, two-tone tool silhouette next to the actor. The active button
    /// is encoded spatially, so hue alone never carries the action.
    pub fn draw_pointer_cue(
        &mut self,
        cue: PointerCue,
        center: [f32; 2],
        scale: f32,
        color: Rgba,
        press: f32,
    ) {
        let [x, y] = center;
        let ink = Rgba::new(16, 37, 68, color.a);
        let paper = Rgba::new(255, 250, 240, color.a);
        let s = scale;
        if cue.is_click() {
            let y = y + press * 1.5 * s;
            self.fill_round_rect(x - 7.0 * s, y - 10.0 * s, 14.0 * s, 20.0 * s, 6.0 * s, ink);
            self.fill_round_rect(x - 5.5 * s, y - 8.5 * s, 11.0 * s, 17.0 * s, 4.5 * s, paper);
            self.draw_line(x - 5.5 * s, y, x + 5.5 * s, y, 1.3 * s, ink);
            self.draw_line(x, y - 8.5 * s, x, y, 1.3 * s, ink);
            let bx = x + match cue {
                PointerCue::Right => 3.0,
                PointerCue::Middle => 0.0,
                _ => -3.0,
            } * s;
            self.draw_line(bx, y - 6.0 * s, bx, y - 2.8 * s, 4.6 * s, ink);
            self.draw_line(bx, y - 6.0 * s, bx, y - 2.8 * s, 2.5 * s, color);
            if cue == PointerCue::Double {
                for dx in [-2.2, 2.2] {
                    self.fill_circle(x + dx * s, y + 4.0 * s, 1.4 * s, ink);
                }
            }
            return;
        }
        for (tint, width) in [(ink, 3.4 * s), (paper, 1.6 * s)] {
            let line = |canvas: &mut Self, ax: f32, ay: f32, bx: f32, by: f32| {
                canvas.draw_line(x + ax * s, y + ay * s, x + bx * s, y + by * s, width, tint);
            };
            match cue {
                PointerCue::Orbit => {
                    self.stroke_progress_arc(x, y, 7.0 * s, width, 0.83, tint);
                    line(self, -6.0, -6.0, -2.0, -7.0);
                    line(self, -2.0, -7.0, -4.0, -3.5);
                }
                PointerCue::Pan => {
                    for k in [-1.0, 1.0] {
                        line(self, 0.0, 0.0, k * 8.0, 0.0);
                        line(self, 0.0, 0.0, 0.0, k * 8.0);
                        for j in [-2.5, 2.5] {
                            line(self, k * 8.0, 0.0, k * 5.5, j);
                            line(self, 0.0, k * 8.0, j, k * 5.5);
                        }
                    }
                }
                PointerCue::Zoom => {
                    self.stroke_circle(x - 2.0 * s, y - 2.0 * s, 5.5 * s, width, tint);
                    line(self, 2.0, 2.0, 7.5, 7.5);
                }
                PointerCue::Sculpt => {
                    line(self, -3.0, 3.0, 6.0, -6.0);
                    self.fill_circle(x - 5.0 * s, y + 5.0 * s, width * 0.5 + 1.9 * s, tint);
                }
                _ => {}
            }
        }
    }

    /// Crisp 4-point star sparkle for celebration & star click bursts.
    pub fn draw_four_point_star(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        thickness: f32,
        color: Rgba,
    ) {
        if radius <= 0.5 || color.a == 0 {
            return;
        }
        self.draw_line(cx - radius, cy, cx + radius, cy, thickness, color);
        self.draw_line(cx, cy - radius, cx, cy + radius, thickness, color);
        let diag = radius * 0.48;
        let sub = (thickness * 0.72).max(1.0);
        self.draw_line(
            cx - diag,
            cy - diag,
            cx + diag,
            cy + diag,
            sub,
            color.with_alpha_scale(0.8),
        );
        self.draw_line(
            cx - diag,
            cy + diag,
            cx + diag,
            cy - diag,
            sub,
            color.with_alpha_scale(0.8),
        );
        self.fill_circle(cx, cy, (thickness * 0.85).max(1.4), color);
    }

    /// Bilinearly-sampled RGBA8888 sprite blitter with optional horizontal gaze flip,
    /// squash-and-stretch box scaling, and alpha compositing onto premultiplied BGRA32.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_sprite_rgba(
        &mut self,
        sprite_w: u32,
        sprite_h: u32,
        rgba: &[u8],
        cx: f32,
        cy: f32,
        half_w: f32,
        half_h: f32,
        flip_x: bool,
        opacity: f32,
    ) {
        self.draw_sprite_region_rgba(
            sprite_w, sprite_h, rgba, 0, 0, sprite_w, sprite_h, cx, cy, half_w, half_h, flip_x,
            opacity,
        );
    }

    /// Draw a verified shared cursor contract sprite so its scaled NW hotspot
    /// lands exactly at `(tip_x, tip_y)` at any DPI scale.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub fn draw_contract_cursor(
        &mut self,
        sprite_w: u32,
        sprite_h: u32,
        rgba: &[u8],
        tip_x: f32,
        tip_y: f32,
        logical_size: u32,
        logical_anchor: [u32; 2],
        scale: f32,
        opacity: f32,
    ) {
        if logical_size == 0 || scale <= 0.0 {
            return;
        }
        let draw_size = logical_size as f32 * scale;
        let half = draw_size * 0.5;
        let anchor_x = draw_size * (logical_anchor[0] as f32 / logical_size as f32);
        let anchor_y = draw_size * (logical_anchor[1] as f32 / logical_size as f32);
        self.draw_sprite_rgba(
            sprite_w,
            sprite_h,
            rgba,
            tip_x - anchor_x + half,
            tip_y - anchor_y + half,
            half,
            half,
            false,
            opacity,
        );
    }

    /// Bilinearly-sampled sub-rectangle blitter from an RGBA8888 sprite atlas (zero per-frame slicing).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_sprite_region_rgba(
        &mut self,
        atlas_w: u32,
        atlas_h: u32,
        rgba: &[u8],
        src_x: u32,
        src_y: u32,
        src_w: u32,
        src_h: u32,
        cx: f32,
        cy: f32,
        half_w: f32,
        half_h: f32,
        flip_x: bool,
        opacity: f32,
    ) {
        if atlas_w == 0
            || atlas_h == 0
            || src_w == 0
            || src_h == 0
            || src_x + src_w > atlas_w
            || src_y + src_h > atlas_h
            || half_w <= 0.5
            || half_h <= 0.5
            || opacity <= 0.005
            || rgba.len() < (atlas_w as usize) * (atlas_h as usize) * 4
        {
            return;
        }
        let x0 = (cx - half_w).floor() as i32;
        let y0 = (cy - half_h).floor() as i32;
        let x1 = (cx + half_w).ceil() as i32;
        let y1 = (cy + half_h).ceil() as i32;
        let dx0 = x0.max(0);
        let dy0 = y0.max(0);
        let dx1 = x1.min(self.width - 1);
        let dy1 = y1.min(self.height - 1);
        if dx1 < dx0 || dy1 < dy0 {
            return;
        }
        self.mark_dirty(dx0, dy0, dx1 + 1, dy1 + 1);

        let left_edge = cx - half_w;
        let top_edge = cy - half_h;
        let atlas_w_usize = atlas_w as usize;
        let canvas_w_usize = self.width as usize;
        let op_u32 = (opacity.clamp(0.0, 1.0) * 256.0 + 0.5) as u32;
        if op_u32 == 0 {
            return;
        }

        // Exact 1:1 unflipped opaque-opacity fast path (common at 1.0x DPI for 128px sprites)
        if !flip_x
            && op_u32 == 256
            && ((half_w * 2.0) - src_w as f32).abs() < 0.05
            && ((half_h * 2.0) - src_h as f32).abs() < 0.05
            && (left_edge - left_edge.round()).abs() < 0.05
            && (top_edge - top_edge.round()).abs() < 0.05
        {
            let base_x = left_edge.round() as i32;
            let base_y = top_edge.round() as i32;
            let copy_x0 = dx0.max(base_x);
            let copy_x1 = dx1.min(base_x + src_w as i32 - 1);
            let copy_y0 = dy0.max(base_y);
            let copy_y1 = dy1.min(base_y + src_h as i32 - 1);
            if copy_x1 >= copy_x0 && copy_y1 >= copy_y0 {
                let sx_off = src_x as usize + (copy_x0 - base_x) as usize;
                let span_px = (copy_x1 - copy_x0 + 1) as usize;
                for y in copy_y0..=copy_y1 {
                    let sy = src_y as usize + (y - base_y) as usize;
                    let src_start = (sy * atlas_w_usize + sx_off) * 4;
                    let dst_start = ((y as usize) * canvas_w_usize + copy_x0 as usize) * 4;
                    let src_row = &rgba[src_start..src_start + span_px * 4];
                    let dst_row = &mut self.pixels[dst_start..dst_start + span_px * 4];
                    for (spx, dpx) in src_row
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
                    {
                        let sa = spx[3];
                        if sa == 0 {
                            continue;
                        }
                        if sa == 255 {
                            dpx[0] = spx[2];
                            dpx[1] = spx[1];
                            dpx[2] = spx[0];
                            dpx[3] = 255;
                            continue;
                        }
                        let sa_u = u32::from(sa);
                        let sb = (u32::from(spx[2]) * sa_u + 127) / 255;
                        let sg = (u32::from(spx[1]) * sa_u + 127) / 255;
                        let sr = (u32::from(spx[0]) * sa_u + 127) / 255;
                        if dpx[3] == 0 {
                            dpx[0] = sb as u8;
                            dpx[1] = sg as u8;
                            dpx[2] = sr as u8;
                            dpx[3] = sa;
                        } else {
                            let inv = 255 - sa_u;
                            dpx[0] = (sb + (u32::from(dpx[0]) * inv + 127) / 255).min(255) as u8;
                            dpx[1] = (sg + (u32::from(dpx[1]) * inv + 127) / 255).min(255) as u8;
                            dpx[2] = (sr + (u32::from(dpx[2]) * inv + 127) / 255).min(255) as u8;
                            dpx[3] = (sa_u + (u32::from(dpx[3]) * inv + 127) / 255).min(255) as u8;
                        }
                    }
                }
                return;
            }
        }

        // General scaled path: precompute X sampling table + 8.8 fixed-point premultiplied bilinear
        #[derive(Clone, Copy, Default)]
        struct XSample {
            valid: bool,
            sx0_off: usize,
            sx1_off: usize,
            wx0: u32,
            wx1: u32,
        }

        let inv_w = 1.0 / (half_w * 2.0);
        let inv_h = 1.0 / (half_h * 2.0);
        let max_lx = (src_w - 1) as f32;
        let max_ly = (src_h - 1) as f32;
        let max_sx = (src_x + src_w - 1) as usize;
        let max_sy = (src_y + src_h - 1) as usize;
        let dst_w = (dx1 - dx0 + 1) as usize;

        let mut stack_xs = [XSample::default(); 512];
        let mut heap_xs = Vec::new();
        let x_samples: &mut [XSample] = if dst_w <= stack_xs.len() {
            &mut stack_xs[..dst_w]
        } else {
            heap_xs.resize(dst_w, XSample::default());
            &mut heap_xs
        };
        for (idx, x) in (dx0..=dx1).enumerate() {
            let mut u = ((x as f32 + 0.5) - left_edge) * inv_w;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            if flip_x {
                u = 1.0 - u;
            }
            let lx = u * max_lx;
            let lx_floor = lx.floor();
            let sx0 = src_x as usize + lx_floor as usize;
            let sx1 = (sx0 + 1).min(max_sx);
            let fx_q = ((lx - lx_floor) * 256.0 + 0.5).clamp(0.0, 256.0) as u32;
            x_samples[idx] = XSample {
                valid: true,
                sx0_off: sx0 * 4,
                sx1_off: sx1 * 4,
                wx0: 256 - fx_q,
                wx1: fx_q,
            };
        }

        for y in dy0..=dy1 {
            let v = ((y as f32 + 0.5) - top_edge) * inv_h;
            if !(0.0..=1.0).contains(&v) {
                continue;
            }
            let ly = v * max_ly;
            let ly_floor = ly.floor();
            let sy0 = src_y as usize + ly_floor as usize;
            let sy1 = (sy0 + 1).min(max_sy);
            let wy1 = ((ly - ly_floor) * 256.0 + 0.5).clamp(0.0, 256.0) as u32;
            let wy0 = 256 - wy1;
            let sy0_row = sy0 * atlas_w_usize * 4;
            let sy1_row = sy1 * atlas_w_usize * 4;
            let dst_row_start = ((y as usize) * canvas_w_usize + dx0 as usize) * 4;
            let dst_row = &mut self.pixels[dst_row_start..dst_row_start + dst_w * 4];

            for (xs, dpx) in x_samples
                .iter()
                .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
            {
                if !xs.valid {
                    continue;
                }
                let i00 = sy0_row + xs.sx0_off;
                let i10 = sy0_row + xs.sx1_off;
                let i01 = sy1_row + xs.sx0_off;
                let i11 = sy1_row + xs.sx1_off;

                let a00 = rgba[i00 + 3];
                let a10 = rgba[i10 + 3];
                let a01 = rgba[i01 + 3];
                let a11 = rgba[i11 + 3];
                if (a00 | a10 | a01 | a11) == 0 {
                    continue;
                }

                let w00 = (xs.wx0 * wy0) >> 8;
                let w10 = (xs.wx1 * wy0) >> 8;
                let w01 = (xs.wx0 * wy1) >> 8;
                let w11 = 256 - w00 - w10 - w01;

                // Opaque-quad fast path: zero alpha multiplies and zero destination reads
                if (a00 & a10 & a01 & a11) == 255 && op_u32 == 256 {
                    let r = (u32::from(rgba[i00]) * w00
                        + u32::from(rgba[i10]) * w10
                        + u32::from(rgba[i01]) * w01
                        + u32::from(rgba[i11]) * w11
                        + 128)
                        >> 8;
                    let g = (u32::from(rgba[i00 + 1]) * w00
                        + u32::from(rgba[i10 + 1]) * w10
                        + u32::from(rgba[i01 + 1]) * w01
                        + u32::from(rgba[i11 + 1]) * w11
                        + 128)
                        >> 8;
                    let b = (u32::from(rgba[i00 + 2]) * w00
                        + u32::from(rgba[i10 + 2]) * w10
                        + u32::from(rgba[i01 + 2]) * w01
                        + u32::from(rgba[i11 + 2]) * w11
                        + 128)
                        >> 8;
                    dpx[0] = b.min(255) as u8;
                    dpx[1] = g.min(255) as u8;
                    dpx[2] = r.min(255) as u8;
                    dpx[3] = 255;
                    continue;
                }

                let a00_w = u32::from(a00) * w00;
                let a10_w = u32::from(a10) * w10;
                let a01_w = u32::from(a01) * w01;
                let a11_w = u32::from(a11) * w11;
                let a_sum = a00_w + a10_w + a01_w + a11_w;
                if a_sum <= 256 {
                    continue;
                }
                let sa = ((a_sum * op_u32 + 32768) >> 16).min(255);
                if sa == 0 {
                    continue;
                }
                let r_sum = u32::from(rgba[i00]) * a00_w
                    + u32::from(rgba[i10]) * a10_w
                    + u32::from(rgba[i01]) * a01_w
                    + u32::from(rgba[i11]) * a11_w;
                let g_sum = u32::from(rgba[i00 + 1]) * a00_w
                    + u32::from(rgba[i10 + 1]) * a10_w
                    + u32::from(rgba[i01 + 1]) * a01_w
                    + u32::from(rgba[i11 + 1]) * a11_w;
                let b_sum = u32::from(rgba[i00 + 2]) * a00_w
                    + u32::from(rgba[i10 + 2]) * a10_w
                    + u32::from(rgba[i01 + 2]) * a01_w
                    + u32::from(rgba[i11 + 2]) * a11_w;
                let sr = (((r_sum / 255) * op_u32 + 32768) >> 16).min(sa);
                let sg = (((g_sum / 255) * op_u32 + 32768) >> 16).min(sa);
                let sb = (((b_sum / 255) * op_u32 + 32768) >> 16).min(sa);

                if dpx[3] == 0 {
                    dpx[0] = sb as u8;
                    dpx[1] = sg as u8;
                    dpx[2] = sr as u8;
                    dpx[3] = sa as u8;
                } else {
                    let inv = 255 - sa;
                    dpx[0] = (sb + (u32::from(dpx[0]) * inv + 127) / 255).min(255) as u8;
                    dpx[1] = (sg + (u32::from(dpx[1]) * inv + 127) / 255).min(255) as u8;
                    dpx[2] = (sr + (u32::from(dpx[2]) * inv + 127) / 255).min(255) as u8;
                    dpx[3] = (sa + (u32::from(dpx[3]) * inv + 127) / 255).min(255) as u8;
                }
            }
        }
    }

    /// Glowing quadratic Bezier handoff arc with an animated travelling energy pulse.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_handoff_arc(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        scale: f32,
        color: Rgba,
        progress: f32,
    ) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let dist = dx.hypot(dy);
        if dist < 12.0 || color.a == 0 {
            return;
        }
        // Arc control point bowed upward/perpendicular
        let lift = (dist * 0.24).clamp(24.0 * scale, 110.0 * scale);
        let cx = (x0 + x1) * 0.5;
        let cy = (y0 + y1) * 0.5 - lift;
        let segments = 14usize;
        let mut prev = (x0, y0);
        for i in 1..=segments {
            let t = i as f32 / segments as f32;
            let omt = 1.0 - t;
            let px = omt * omt * x0 + 2.0 * omt * t * cx + t * t * x1;
            let py = omt * omt * y0 + 2.0 * omt * t * cy + t * t * y1;
            if i % 2 == 1 {
                self.draw_line(
                    prev.0,
                    prev.1,
                    px,
                    py,
                    2.0 * scale,
                    color.with_alpha_scale(0.8),
                );
            }
            prev = (px, py);
        }
        // Travelling glowing bead along arc
        let bt = progress.clamp(0.0, 1.0);
        let omt = 1.0 - bt;
        let bx = omt * omt * x0 + 2.0 * omt * bt * cx + bt * bt * x1;
        let by = omt * omt * y0 + 2.0 * omt * bt * cy + bt * bt * y1;
        self.fill_circle(bx, by, 7.5 * scale, color.with_alpha_scale(0.35));
        self.fill_circle(bx, by, 3.8 * scale, Rgba::new(255, 255, 255, color.a));
    }

    /// Subtle corner-bracketed 3D workspace zone claimed by one agent.
    pub fn draw_zone_rect(&mut self, rect: [f32; 4], scale: f32, color: Rgba) {
        let [x, y, w, h] = rect;
        if w < 12.0 || h < 12.0 || color.a == 0 {
            return;
        }
        self.fill_round_rect(x, y, w, h, 10.0 * scale, color.with_alpha_scale(0.06));
        let corner = (16.0 * scale).min(w * 0.28).min(h * 0.28);
        let th = 1.8 * scale;
        let edge = color.with_alpha_scale(0.55);
        // 4 crisp corner brackets
        self.draw_line(x, y, x + corner, y, th, edge);
        self.draw_line(x, y, x, y + corner, th, edge);
        self.draw_line(x + w, y, x + w - corner, y, th, edge);
        self.draw_line(x + w, y, x + w, y + corner, th, edge);
        self.draw_line(x, y + h, x + corner, y + h, th, edge);
        self.draw_line(x, y + h, x, y + h - corner, th, edge);
        self.draw_line(x + w, y + h, x + w - corner, y + h, th, edge);
        self.draw_line(x + w, y + h, x + w, y + h - corner, th, edge);
    }

    /// Antialiased polygon fill + optional outline (used for sleek cursor pointer).
    pub fn fill_and_stroke_polygon(
        &mut self,
        pts: &[(f32, f32)],
        fill: Rgba,
        stroke: Rgba,
        stroke_width: f32,
    ) {
        if pts.len() < 3 {
            return;
        }
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for &(x, y) in pts {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let pad = stroke_width * 0.5 + 1.5;
        let ix0 = (min_x - pad).floor() as i32;
        let ix1 = (max_x + pad).ceil() as i32;
        let iy0 = (min_y - pad).floor() as i32;
        let iy1 = (max_y + pad).ceil() as i32;
        self.mark_dirty(ix0, iy0, ix1 + 1, iy1 + 1);
        for y in iy0.max(0)..=iy1.min(self.height - 1) {
            let py = y as f32 + 0.5;
            for x in ix0.max(0)..=ix1.min(self.width - 1) {
                let px = x as f32 + 0.5;
                let mut inside = false;
                let mut min_edge_d2 = f32::INFINITY;
                let n = pts.len();
                for i in 0..n {
                    let (ax, ay) = pts[i];
                    let (bx, by) = pts[(i + 1) % n];
                    if ((ay > py) != (by > py)) && (px < (bx - ax) * (py - ay) / (by - ay) + ax) {
                        inside = !inside;
                    }
                    let ex = bx - ax;
                    let ey = by - ay;
                    let t = (((px - ax) * ex + (py - ay) * ey) / (ex * ex + ey * ey).max(1e-5))
                        .clamp(0.0, 1.0);
                    let dx = px - (ax + t * ex);
                    let dy = py - (ay + t * ey);
                    min_edge_d2 = min_edge_d2.min(dx * dx + dy * dy);
                }
                let min_edge_dist = min_edge_d2.sqrt();
                let signed = if inside {
                    -min_edge_dist
                } else {
                    min_edge_dist
                };
                let fill_cov = (0.5 - signed).clamp(0.0, 1.0);
                if fill_cov > 0.0 {
                    self.blend_pixel(x, y, fill, fill_cov);
                }
                if stroke_width > 0.0 {
                    let stroke_cov = (0.5 - (min_edge_dist - stroke_width * 0.5)).clamp(0.0, 1.0);
                    if stroke_cov > 0.0 {
                        self.blend_pixel(x, y, stroke, stroke_cov);
                    }
                }
            }
        }
    }
}

/// Text layout emitted by `draw_swarm_cursor_chrome` / `draw_goop_scene`.
pub(crate) struct CursorTextLayout {
    pub title_text: String,
    pub title_rect: [i32; 4],
    pub title_color: Option<(u8, u8, u8)>,
    pub compact_font: bool,
    pub detail_rect: Option<[i32; 4]>,
    pub detail_text: Option<String>,
    pub detail_opacity: f32,
    pub opacity: f32,
}

/// Format the headline text for a cursor according to its LOD tier.
pub(crate) fn format_cursor_title(cursor: &ActiveSwarmCursor, style: CursorLodStyle) -> String {
    match style {
        CursorLodStyle::HiveMini => {
            if cursor.target_progress.is_some() {
                let pct = (cursor.display_progress * 100.0).round() as i32;
                format!("{} {}%", cursor.name, pct.clamp(0, 100))
            } else {
                cursor.name.clone()
            }
        }
        CursorLodStyle::Compact | CursorLodStyle::Full => {
            match (&cursor.verb, cursor.target_progress) {
                (Some(verb), Some(_)) => {
                    let pct = (cursor.display_progress * 100.0).round() as i32;
                    format!("{} · {} {}%", cursor.name, verb, pct.clamp(0, 100))
                }
                (Some(verb), None) => format!("{} · {}", cursor.name, verb),
                (None, Some(_)) => {
                    let pct = (cursor.display_progress * 100.0).round() as i32;
                    format!("{} · {}%", cursor.name, pct.clamp(0, 100))
                }
                (None, None) => cursor.name.clone(),
            }
        }
    }
}

/// Compute desired pill + detail bounding rect `[x, y, w, h]` before 2D repulsion.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_desired_pill_rect(
    cursor: &ActiveSwarmCursor,
    style: CursorLodStyle,
    scale: f32,
    measured_title_px: i32,
    measured_detail_px: i32,
    canvas_w: i32,
    canvas_h: i32,
    reserved_right: i32,
) -> ([i32; 4], i32, i32) {
    let (avatar_d, pad_x, gap, pill_h) = match style {
        CursorLodStyle::HiveMini => (
            (18.0 * scale).round() as i32,
            (6.0 * scale).round() as i32,
            (5.0 * scale).round() as i32,
            (25.0 * scale).round() as i32,
        ),
        CursorLodStyle::Compact => (
            (22.0 * scale).round() as i32,
            (8.0 * scale).round() as i32,
            (7.0 * scale).round() as i32,
            (31.0 * scale).round() as i32,
        ),
        CursorLodStyle::Full => (
            (26.0 * scale).round() as i32,
            (10.0 * scale).round() as i32,
            (8.0 * scale).round() as i32,
            (36.0 * scale).round() as i32,
        ),
    };
    let pill_w = (pad_x + avatar_d + gap + measured_title_px + pad_x).max((78.0 * scale) as i32);
    let show_detail =
        style == CursorLodStyle::Full && cursor.detail.is_some() && cursor.detail_opacity > 0.02;
    let total_h = if show_detail {
        pill_h + (29.0 * scale).round() as i32
    } else {
        pill_h
    };
    let total_w = if show_detail {
        pill_w.max(measured_detail_px + (18.0 * scale).round() as i32)
    } else {
        pill_w
    };
    let cx = cursor.x as i32;
    let cy = cursor.y as i32;
    let max_right = (canvas_w - reserved_right - 10).max(200);
    let mut px = cx + (16.0 * scale).round() as i32;
    if px + total_w > max_right {
        px = (cx - total_w - (14.0 * scale).round() as i32).max(10);
    }
    let mut py = cy + (14.0 * scale).round() as i32;
    if py + total_h > canvas_h - 14 {
        py = (cy - total_h - (14.0 * scale).round() as i32).max(54);
    }
    ([px, py, total_w, total_h], pill_w, pill_h)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_swarm_cursor_chrome(
    canvas: &mut Canvas<'_>,
    cursor: &ActiveSwarmCursor,
    style: CursorLodStyle,
    scale: f32,
    title_text: String,
    pill_x: i32,
    pill_y: i32,
    pill_w: i32,
    pill_h: i32,
    measured_detail_px: i32,
) -> CursorTextLayout {
    let op = cursor.opacity;
    let (r, g, b) = cursor.rgb;
    let accent = Rgba::new(r, g, b, (255.0 * op) as u8);
    let white = Rgba::new(255, 255, 255, (255.0 * op) as u8);
    let cx = cursor.x as f32;
    let cy = cursor.y as f32;

    // 0. Claimed 3D workspace zone brackets
    if let Some(zone) = cursor.zone_rect {
        canvas.draw_zone_rect(zone, scale, accent);
    }

    // 1. Optional target highlight box
    if let Some([rx, ry, rw, rh]) = cursor.highlight_rect {
        let edge = Rgba::new(r, g, b, (215.0 * op) as u8);
        canvas.stroke_round_rect(rx, ry, rw, rh, 8.0 * scale, 2.0 * scale, edge);
    }

    // 2. Handoff Bezier arc from peer agent
    if let Some([hx, hy]) = cursor.handoff_from {
        let life = (1.0 - cursor.handoff_age_secs / 1.65).clamp(0.0, 1.0);
        let travel = (cursor.handoff_age_secs / 0.85).clamp(0.0, 1.0);
        canvas.draw_handoff_arc(
            hx,
            hy,
            cx,
            cy,
            scale,
            Rgba::new(r, g, b, (235.0 * op * life) as u8),
            travel,
        );
    }

    // 3. Optional rubber-band guide line (NURBS CVs / node wire / bone chain)
    if let Some([ox, oy]) = cursor.rubber_band_from {
        canvas.draw_dashed_line(
            ox,
            oy,
            cx,
            cy,
            2.1 * scale,
            7.0 * scale,
            5.0 * scale,
            Rgba::new(r, g, b, (215.0 * op) as u8),
        );
        canvas.fill_circle(ox, oy, 4.5 * scale, accent);
        canvas.fill_circle(ox, oy, 2.0 * scale, white);
    }

    // 4. Smooth motion comet trail
    for i in 1..cursor.trail.len() {
        let prev = cursor.trail[i - 1];
        let curr = cursor.trail[i];
        let frac = (i as f32) / (cursor.trail.len() as f32);
        let age_fade = (1.0 - curr.age_secs / 0.42).clamp(0.0, 1.0);
        let trail_a = (135.0 * frac * age_fade * op) as u8;
        canvas.draw_line(
            prev.x,
            prev.y,
            curr.x,
            curr.y,
            (1.4 + 2.4 * frac) * scale,
            Rgba::new(r, g, b, trail_a),
        );
    }

    if !cursor.reduced_motion
        && let Some(pulse) = cursor.pulse
    {
        canvas.draw_contact(
            pulse.point,
            pulse.rect,
            pulse.beat_age(),
            SwarmBurstKind::Rings,
            accent,
            scale,
        );
    }

    // 6. Subtle connector leader line if 2D repulsion displaced the pill from cursor tip
    let pill_anchor_x = (pill_x + 12) as f32;
    let pill_anchor_y = (pill_y + pill_h / 2) as f32;
    let dist_to_pill = (pill_anchor_x - cx).hypot(pill_anchor_y - cy);
    if dist_to_pill > 46.0 * scale {
        canvas.draw_line(
            cx + 6.0 * scale,
            cy + 6.0 * scale,
            pill_anchor_x,
            pill_anchor_y,
            1.2 * scale,
            Rgba::new(r, g, b, (115.0 * op) as u8),
        );
    }

    // 7. Tool-morphing vector cursor glyph
    let tool_scale = if style == CursorLodStyle::HiveMini {
        scale * 0.86
    } else {
        scale
    };
    draw_tool_cursor(
        canvas,
        cursor.tool,
        cx,
        cy,
        tool_scale,
        accent,
        white,
        op,
        cursor.anim_phase,
    );
    if let Some(cue) = cursor.pointer_cue {
        let press = cursor.pulse.map_or(0.0, |p| press_weight(p.beat_age()));
        canvas.draw_pointer_cue(
            cue,
            [cx - 12.0 * scale, cy - 12.0 * scale],
            tool_scale,
            accent,
            press,
        );
    }

    // 8. Pill Badge with Agent Bot Avatar + Progress Ring + Progress Bar
    let (avatar_d, pad_x, gap) = match style {
        CursorLodStyle::HiveMini => (
            (18.0 * scale).round() as i32,
            (6.0 * scale).round() as i32,
            (5.0 * scale).round() as i32,
        ),
        CursorLodStyle::Compact => (
            (22.0 * scale).round() as i32,
            (8.0 * scale).round() as i32,
            (7.0 * scale).round() as i32,
        ),
        CursorLodStyle::Full => (
            (26.0 * scale).round() as i32,
            (10.0 * scale).round() as i32,
            (8.0 * scale).round() as i32,
        ),
    };
    let pill_r = (pill_h as f32) * 0.5;

    // Soft drop shadow
    canvas.fill_round_rect(
        pill_x as f32 + 2.0 * scale,
        pill_y as f32 + 3.0 * scale,
        pill_w as f32,
        pill_h as f32,
        pill_r,
        Rgba::new(0, 0, 0, (115.0 * op) as u8),
    );
    // Dark translucent glass pill
    let bg_alpha = if style == CursorLodStyle::HiveMini {
        (205.0 * op) as u8
    } else {
        (234.0 * op) as u8
    };
    canvas.fill_round_rect(
        pill_x as f32,
        pill_y as f32,
        pill_w as f32,
        pill_h as f32,
        pill_r,
        Rgba::new(14, 20, 32, bg_alpha),
    );
    canvas.stroke_round_rect(
        pill_x as f32,
        pill_y as f32,
        pill_w as f32,
        pill_h as f32,
        pill_r,
        (if style == CursorLodStyle::HiveMini {
            1.2
        } else {
            1.6
        }) * scale,
        Rgba::new(r, g, b, (220.0 * op) as u8),
    );

    if cursor.target_progress.is_some() {
        let bar_x = pill_x as f32 + (pad_x + avatar_d + gap) as f32;
        let bar_w = (pill_w - pad_x - avatar_d - gap - pad_x).max(20) as f32;
        let bar_h = (if style == CursorLodStyle::HiveMini {
            2.4
        } else {
            3.2
        }) * scale;
        let bar_y = (pill_y + pill_h) as f32
            - (if style == CursorLodStyle::HiveMini {
                4.2
            } else {
                6.0
            }) * scale;
        canvas.fill_round_rect(
            bar_x,
            bar_y,
            bar_w,
            bar_h,
            bar_h * 0.5,
            Rgba::new(255, 255, 255, (42.0 * op) as u8),
        );
        let fill_w = (bar_w * cursor.display_progress.clamp(0.0, 1.0)).max(bar_h);
        canvas.fill_round_rect(bar_x, bar_y, fill_w, bar_h, bar_h * 0.5, accent);
    }

    // Mini-bot avatar medallion + circular progress halo
    let av_cx = pill_x as f32 + pad_x as f32 + (avatar_d as f32) * 0.5;
    let av_cy = pill_y as f32 + (pill_h as f32) * 0.5;
    let av_r = (avatar_d as f32) * 0.44;
    canvas.fill_circle(av_cx, av_cy, av_r, accent);
    draw_agent_bot_avatar(canvas, av_cx, av_cy, av_r, cursor.tool, op);
    if cursor.target_progress.is_some() && style != CursorLodStyle::HiveMini {
        canvas.stroke_circle(
            av_cx,
            av_cy,
            av_r + 2.0 * scale,
            1.6 * scale,
            Rgba::new(255, 255, 255, (45.0 * op) as u8),
        );
        canvas.stroke_progress_arc(
            av_cx,
            av_cy,
            av_r + 2.0 * scale,
            2.0 * scale,
            cursor.display_progress,
            white,
        );
    }

    let title_top_offset = if cursor.target_progress.is_some() {
        (if style == CursorLodStyle::HiveMini {
            1.5
        } else {
            3.0
        } * scale) as i32
    } else {
        (5.0 * scale) as i32
    };
    let title_rect = [
        pill_x + pad_x + avatar_d + gap,
        pill_y + title_top_offset,
        pill_x + pill_w - pad_x,
        pill_y + pill_h - (4.0 * scale) as i32,
    ];

    // 9. Auto-fading Action Annotation Toast (only in Full LOD / focal promoted cursors)
    let (detail_rect, detail_text) = if style == CursorLodStyle::Full
        && let Some(detail) = cursor
            .detail
            .as_ref()
            .filter(|_| cursor.detail_opacity > 0.02)
    {
        let dop = op * cursor.detail_opacity;
        let dh = (24.0 * scale).round() as i32;
        let dw = (measured_detail_px + (18.0 * scale).round() as i32).max((80.0 * scale) as i32);
        let dx = pill_x.clamp(8, (canvas.width - dw - 8).max(8));
        let dy = pill_y + pill_h + (5.0 * scale).round() as i32;
        if dy + dh < canvas.height - 4 {
            canvas.fill_round_rect(
                dx as f32 + 1.5 * scale,
                dy as f32 + 2.0 * scale,
                dw as f32,
                dh as f32,
                7.0 * scale,
                Rgba::new(0, 0, 0, (95.0 * dop) as u8),
            );
            canvas.fill_round_rect(
                dx as f32,
                dy as f32,
                dw as f32,
                dh as f32,
                7.0 * scale,
                Rgba::new(19, 25, 38, (218.0 * dop) as u8),
            );
            canvas.stroke_round_rect(
                dx as f32,
                dy as f32,
                dw as f32,
                dh as f32,
                7.0 * scale,
                1.0 * scale,
                Rgba::new(r, g, b, (135.0 * dop) as u8),
            );
            (
                Some([
                    dx + (9.0 * scale) as i32,
                    dy + (3.0 * scale) as i32,
                    dx + dw - (6.0 * scale) as i32,
                    dy + dh - (2.0 * scale) as i32,
                ]),
                Some(detail.clone()),
            )
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    CursorTextLayout {
        title_text,
        title_rect,
        title_color: None,
        compact_font: style == CursorLodStyle::HiveMini,
        detail_rect,
        detail_text,
        detail_opacity: cursor.detail_opacity,
        opacity: op,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_tool_cursor(
    canvas: &mut Canvas<'_>,
    tool: SwarmCursorTool,
    cx: f32,
    cy: f32,
    scale: f32,
    accent: Rgba,
    white: Rgba,
    op: f32,
    phase: f32,
) {
    let draw_arrow = |canvas: &mut Canvas<'_>, ox: f32, oy: f32, s: f32| {
        let shadow_pts = [
            (ox + 1.5 * s, oy + 2.5 * s),
            (ox + 1.5 * s, oy + 20.5 * s),
            (ox + 6.5 * s, oy + 16.0 * s),
            (ox + 10.5 * s, oy + 22.0 * s),
            (ox + 13.0 * s, oy + 20.5 * s),
            (ox + 9.2 * s, oy + 14.8 * s),
            (ox + 15.5 * s, oy + 14.5 * s),
        ];
        canvas.fill_and_stroke_polygon(
            &shadow_pts,
            Rgba::new(0, 0, 0, (110.0 * op) as u8),
            Rgba::new(0, 0, 0, 0),
            0.0,
        );
        let pts = [
            (ox, oy),
            (ox, oy + 18.5 * s),
            (ox + 5.0 * s, oy + 14.0 * s),
            (ox + 9.0 * s, oy + 20.0 * s),
            (ox + 11.5 * s, oy + 18.5 * s),
            (ox + 7.7 * s, oy + 12.8 * s),
            (ox + 14.0 * s, oy + 12.5 * s),
        ];
        canvas.fill_and_stroke_polygon(&pts, accent, white, 1.8 * s);
    };

    match tool {
        SwarmCursorTool::Brush => {
            let pulse = 1.0 + 0.08 * phase.sin();
            let ring_r = 15.0 * scale * pulse;
            canvas.stroke_circle(cx, cy, ring_r, 2.0 * scale, accent);
            canvas.stroke_circle(
                cx,
                cy,
                ring_r + 1.5 * scale,
                1.0 * scale,
                white.with_alpha_scale(0.75),
            );
            draw_arrow(canvas, cx + 7.5 * scale, cy + 7.5 * scale, scale * 0.70);
        }
        SwarmCursorTool::Pen | SwarmCursorTool::NodeWire => {
            let arm = 9.5 * scale;
            canvas.draw_line(cx - arm, cy, cx + arm, cy, 1.6 * scale, white);
            canvas.draw_line(cx, cy - arm, cx, cy + arm, 1.6 * scale, white);
            let d = 5.2 * scale;
            let diamond = [(cx, cy - d), (cx + d, cy), (cx, cy + d), (cx - d, cy)];
            canvas.fill_and_stroke_polygon(&diamond, accent, white, 1.6 * scale);
        }
        SwarmCursorTool::RigAxis | SwarmCursorTool::Gizmo => {
            let r = 12.5 * scale;
            canvas.stroke_circle(cx, cy, r, 1.8 * scale, accent);
            canvas.draw_line(
                cx,
                cy,
                cx + 14.0 * scale,
                cy + 3.0 * scale,
                2.1 * scale,
                Rgba::new(255, 78, 78, (245.0 * op) as u8),
            );
            canvas.draw_line(
                cx,
                cy,
                cx,
                cy - 14.0 * scale,
                2.1 * scale,
                Rgba::new(72, 232, 118, (245.0 * op) as u8),
            );
            canvas.draw_line(
                cx,
                cy,
                cx - 10.5 * scale,
                cy + 8.5 * scale,
                2.1 * scale,
                Rgba::new(78, 168, 255, (245.0 * op) as u8),
            );
            canvas.fill_circle(cx, cy, 3.0 * scale, white);
        }
        SwarmCursorTool::Type => {
            let h = 11.0 * scale;
            let w = 4.5 * scale;
            canvas.draw_line(cx, cy - h, cx, cy + h, 2.2 * scale, white);
            canvas.draw_line(cx - w, cy - h, cx + w, cy - h, 2.0 * scale, accent);
            canvas.draw_line(cx - w, cy + h, cx + w, cy + h, 2.0 * scale, accent);
        }
        SwarmCursorTool::Inspect | SwarmCursorTool::Marquee => {
            let b = 11.5 * scale;
            let l = 4.8 * scale;
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                canvas.draw_line(
                    cx + sx * b,
                    cy + sy * b,
                    cx + sx * (b - l),
                    cy + sy * b,
                    2.1 * scale,
                    accent,
                );
                canvas.draw_line(
                    cx + sx * b,
                    cy + sy * b,
                    cx + sx * b,
                    cy + sy * (b - l),
                    2.1 * scale,
                    accent,
                );
            }
        }
        SwarmCursorTool::Pointer
        | SwarmCursorTool::Click
        | SwarmCursorTool::Drag
        | SwarmCursorTool::Relay => {
            draw_arrow(canvas, cx, cy, scale);
        }
    }
}

fn draw_agent_bot_avatar(
    canvas: &mut Canvas<'_>,
    cx: f32,
    cy: f32,
    r: f32,
    tool: SwarmCursorTool,
    op: f32,
) {
    let white = Rgba::new(255, 255, 255, (248.0 * op) as u8);
    let dark = Rgba::new(16, 22, 34, (235.0 * op) as u8);
    let vw = r * 1.18;
    let vh = r * 0.78;
    canvas.fill_round_rect(cx - vw * 0.5, cy - vh * 0.42, vw, vh, vh * 0.42, dark);
    let eye_y = cy - vh * 0.04;
    let eye_dx = vw * 0.22;
    let eye_r = (r * 0.16).max(1.3);
    canvas.fill_circle(cx - eye_dx, eye_y, eye_r, white);
    canvas.fill_circle(cx + eye_dx, eye_y, eye_r, white);
    match tool {
        SwarmCursorTool::Brush | SwarmCursorTool::RigAxis | SwarmCursorTool::Gizmo => {
            canvas.draw_line(cx, cy - vh * 0.44, cx, cy - r * 0.76, 1.2, white);
            canvas.fill_circle(cx, cy - r * 0.78, (r * 0.14).max(1.2), white);
        }
        _ => {
            canvas.fill_round_rect(
                cx - r * 0.28,
                cy - r * 0.72,
                r * 0.56,
                (r * 0.18).max(1.3),
                1.0,
                white,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_contact_style_leaves_the_target_clear_and_expires() {
        use SwarmBurstKind::*;
        for kind in [Rings, Voxels, Sparks, Stars, None] {
            for rect in [Option::None, Some([56.0, 68.0, 80.0, 56.0])] {
                for age in [0.0, PRESS_SECS, 0.20, CLICK_SECS] {
                    let mut pixels = vec![0; 192 * 192 * 4];
                    let mut canvas = Canvas::new(192, 192, &mut pixels);
                    canvas.draw_contact(
                        [96.0, 96.0],
                        rect,
                        age,
                        kind,
                        Rgba::new(22, 185, 230, 255),
                        2.0,
                    );
                    let mut painted = 0;
                    for (i, px) in pixels.as_chunks::<4>().0.iter().enumerate() {
                        if px[3] == 0 {
                            continue;
                        }
                        painted += 1;
                        let x = i % 192;
                        let y = i / 192;
                        if rect.is_some() {
                            assert!(!(56..136).contains(&x) || !(68..124).contains(&y));
                        } else {
                            assert!(!(88..104).contains(&x) || !(88..104).contains(&y));
                            assert!((48..144).contains(&x) && (48..144).contains(&y));
                        }
                    }
                    assert_eq!(
                        painted > 0,
                        kind != None && age < CLICK_SECS,
                        "{kind:?} {age}"
                    );
                }
            }
        }
    }

    #[test]
    fn blend_pixel_handles_empty_and_non_empty_premultiplied_bgra() {
        let mut pixels = vec![0u8; 4 * 4 * 4];
        let mut canvas = Canvas::new(4, 4, &mut pixels);
        canvas.blend_pixel(1, 1, Rgba::new(200, 100, 50, 128), 1.0);
        let idx = (4 + 1) * 4;
        assert_eq!(pixels[idx + 3], 128);
        assert!((i32::from(pixels[idx + 2]) - 100).abs() <= 1);
        assert!((i32::from(pixels[idx + 1]) - 50).abs() <= 1);
        assert!((i32::from(pixels[idx]) - 25).abs() <= 1);

        // Composite semi-transparent white over existing semi-transparent pixel
        let mut canvas2 = Canvas::new(4, 4, &mut pixels);
        canvas2.blend_pixel(1, 1, Rgba::new(255, 255, 255, 128), 0.5);
        assert!(pixels[idx + 3] > 128 && pixels[idx + 3] < 255);
    }

    #[test]
    fn sprite_blitter_avoids_dark_halos_on_transparent_edges() {
        // 2x2 RGBA sprite: left column transparent black, right column opaque white
        let rgba = [
            0, 0, 0, 0, 255, 255, 255, 255, //
            0, 0, 0, 0, 255, 255, 255, 255, //
        ];
        let mut pixels = vec![0u8; 16 * 16 * 4];
        let mut canvas = Canvas::new(16, 16, &mut pixels);
        canvas.draw_sprite_region_rgba(2, 2, &rgba, 0, 0, 2, 2, 8.0, 8.0, 4.0, 4.0, false, 1.0);
        for px in pixels.as_chunks::<4>().0 {
            if px[3] > 0 {
                // Premultiplied white means B==G==R==A (within +/-1 rounding), never dark!
                assert!((i32::from(px[0]) - i32::from(px[3])).abs() <= 2);
                assert!((i32::from(px[1]) - i32::from(px[3])).abs() <= 2);
                assert!((i32::from(px[2]) - i32::from(px[3])).abs() <= 2);
            }
        }
    }

    #[test]
    fn breathing_frame_keeps_hollow_interior_out_of_dirty_rects() {
        let mut pixels = vec![0u8; 400 * 300 * 4];
        let mut canvas = Canvas::new(400, 300, &mut pixels);
        canvas.draw_breathing_frame_rect(
            [0, 0, 400, 300],
            12,
            120,
            (56, 212, 248),
            (19, 118, 153),
            0.5,
        );
        let dirty = canvas.take_dirty();
        assert_eq!(dirty.len(), 4);
        let center_covered = dirty
            .iter()
            .any(|&[x0, y0, x1, y1]| x0 <= 200 && x1 > 200 && y0 <= 150 && y1 > 150);
        assert!(
            !center_covered,
            "hollow frame must not dirty interior: {dirty:?}"
        );
        assert_eq!(pixels[(150 * 400 + 200) * 4 + 3], 0);
    }

    #[test]
    fn span_fill_circle_and_round_rect_preserve_aa_and_valid_premul_bgra() {
        let mut pixels = vec![0u8; 160 * 120 * 4];
        let mut canvas = Canvas::new(160, 120, &mut pixels);
        canvas.fill_round_rect(20.0, 16.0, 100.0, 44.0, 14.0, Rgba::new(20, 30, 50, 220));
        canvas.fill_circle(70.0, 86.0, 18.0, Rgba::new(56, 212, 248, 255));
        // Semi-transparent pill layered on top
        canvas.fill_round_rect(35.0, 22.0, 60.0, 32.0, 8.0, Rgba::new(240, 120, 40, 140));

        // Center of opaque circle must be solid cyan BGRA(248, 212, 56, 255)
        let c_idx = (86 * 160 + 70) * 4;
        assert_eq!(&pixels[c_idx..c_idx + 4], &[248, 212, 56, 255]);
        // Outside corners of rounded rect must remain transparent
        assert_eq!(pixels[(16 * 160 + 20) * 4 + 3], 0);
        // Every pixel must satisfy premultiplied invariant c <= a
        for px in pixels.as_chunks::<4>().0 {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
        }
    }

    #[test]
    fn sprite_blitter_handles_one_to_one_and_scaled_flipped_translucent() {
        // 1:1 exact fast path
        let mut src = vec![0u8; 8 * 8 * 4];
        for y in 1..7 {
            for x in 1..7 {
                let i = (y * 8 + x) * 4;
                src[i] = 200;
                src[i + 1] = 100;
                src[i + 2] = 50;
                src[i + 3] = if x == 1 { 128 } else { 255 };
            }
        }
        let mut dst_1to1 = vec![0u8; 32 * 32 * 4];
        let mut c1 = Canvas::new(32, 32, &mut dst_1to1);
        c1.draw_sprite_region_rgba(8, 8, &src, 0, 0, 8, 8, 12.0, 12.0, 4.0, 4.0, false, 1.0);
        let p_opaque = (12 * 32 + 12) * 4;
        assert_eq!(&dst_1to1[p_opaque..p_opaque + 4], &[50, 100, 200, 255]);
        let p_semi = (12 * 32 + 9) * 4;
        assert_eq!(dst_1to1[p_semi + 3], 128);

        // Scaled + flipped + translucent path
        let mut dst_scaled = vec![0u8; 64 * 64 * 4];
        let mut c2 = Canvas::new(64, 64, &mut dst_scaled);
        c2.draw_sprite_region_rgba(8, 8, &src, 0, 0, 8, 8, 32.0, 32.0, 12.0, 12.0, true, 0.75);
        for px in dst_scaled.as_chunks::<4>().0 {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
        }
        assert!(dst_scaled[(32 * 64 + 32) * 4 + 3] > 150);
    }

    #[test]
    fn full_frame_1080p_canvas_composite_timing() {
        let (w, h) = (1920, 1080);
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        let mut sprite = vec![0u8; 128 * 128 * 4];
        for y in 8..120 {
            for x in 8..120 {
                let i = (y * 128 + x) * 4;
                sprite[i] = 240;
                sprite[i + 1] = 190;
                sprite[i + 2] = 90;
                sprite[i + 3] = if x < 16 { 160 } else { 255 };
            }
        }
        let mut dirty = Vec::new();
        let t0 = std::time::Instant::now();
        let iters = 20u32;
        for _ in 0..iters {
            let mut canvas = Canvas::new(w, h, &mut pixels);
            canvas.clear_rects(&dirty);
            canvas.draw_breathing_frame_rect(
                [0, 0, w, h],
                12,
                110,
                (56, 212, 248),
                (19, 118, 153),
                0.5,
            );
            canvas.fill_round_rect(1420.0, 44.0, 360.0, 34.0, 17.0, Rgba::new(13, 18, 30, 228));
            canvas.fill_round_rect(860.0, 580.0, 220.0, 46.0, 14.0, Rgba::new(16, 24, 39, 235));
            canvas.fill_circle(885.0, 603.0, 14.0, Rgba::new(56, 212, 248, 255));
            canvas.draw_sprite_region_rgba(
                128, 128, &sprite, 0, 0, 128, 128, 960.0, 520.0, 96.0, 96.0, false, 1.0,
            );
            canvas.draw_sprite_region_rgba(
                128, 128, &sprite, 0, 0, 128, 128, 320.0, 180.0, 64.0, 64.0, false, 1.0,
            );
            dirty = canvas.take_dirty();
        }
        let per_frame = t0.elapsed() / iters;
        assert!(!dirty.is_empty());
        eprintln!("1080p full-frame Canvas composite avg={per_frame:?}/frame");
    }

    #[test]
    fn accelerated_stroke_circle_round_rect_and_line_match_exact_geometry() {
        let (w, h) = (220, 180);
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let mut canvas = Canvas::new(w, h, &mut pixels);
        canvas.stroke_circle(60.0, 60.0, 28.0, 3.0, Rgba::new(56, 212, 248, 220));
        canvas.stroke_round_rect(
            100.0,
            20.0,
            100.0,
            120.0,
            18.0,
            2.5,
            Rgba::new(240, 180, 60, 210),
        );
        canvas.draw_line(15.0, 150.0, 195.0, 25.0, 2.2, Rgba::new(244, 63, 94, 240));

        // Center of hollow circle must stay strictly transparent
        assert_eq!(pixels[(60 * w + 60) as usize * 4 + 3], 0);
        // Circle ring rim at (60 + 28, 60) must be painted
        assert!(pixels[(60 * w + 88) as usize * 4 + 3] > 180);
        // Center of hollow rounded rect (150, 80) must stay transparent (except if diagonal crosses it — check (180, 110))
        assert_eq!(pixels[(110 * w + 180) as usize * 4 + 3], 0);
        // Top straight border of rounded rect at (150, 20) and left straight border at (100, 80) must be painted
        assert!(pixels[(20 * w + 150) as usize * 4 + 3] > 150);
        assert!(pixels[(80 * w + 100) as usize * 4 + 3] > 150);
        // Midpoint of diagonal line (105, 87) must be painted
        assert!(pixels[(87 * w + 105) as usize * 4 + 3] > 180);
        // Every pixel obeys premultiplied BGRA invariant
        for px in pixels.as_chunks::<4>().0 {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
        }
    }
}
