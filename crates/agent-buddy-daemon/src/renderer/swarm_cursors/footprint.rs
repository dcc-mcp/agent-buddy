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

pub(super) fn painted_patches(pixels: &[u8], width: usize) -> Vec<Patch> {
    const BAND: usize = 24;
    const GAP: usize = 8;
    if width == 0 {
        return Vec::new();
    }
    let stride = width * 4;
    let mut columns = vec![(BAND, 0); width];
    let mut patches = Vec::new();
    for (band, pixels) in pixels.chunks(stride * BAND).enumerate() {
        columns.fill((BAND, 0));
        let mut previous_wide = false;
        for (y, row) in pixels.chunks_exact(stride).enumerate() {
            // A full horizontal frame edge must not give adjacent, otherwise
            // empty titlebar rows a window as wide as the entire monitor.
            let wide = width > 256 && row.chunks(64).filter(|p| p[3] != 0).count() * 32 > width;
            if y != 0 && wide != previous_wide {
                flush_columns(&columns, band * BAND, GAP, &mut patches);
                columns.fill((BAND, 0));
            }
            previous_wide = wide;
            for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                if pixel[3] != 0 {
                    columns[x].0 = columns[x].0.min(y);
                    columns[x].1 = y + 1;
                }
            }
        }
        flush_columns(&columns, band * BAND, GAP, &mut patches);
    }
    // Coalesce adjacent bands without covering another patch or filling a
    // hollow frame. Its long, thin edges remain separate from interior HUDs.
    let mut i = 0;
    while i < patches.len() {
        let b = patches[i];
        let mut joined = false;
        for j in (0..i).rev() {
            let a = patches[j];
            if a.bottom > b.top
                || b.top - a.bottom > GAP as i32
                || a.right <= b.left
                || b.right <= a.left
            {
                continue;
            }
            let hull = a.union(b);
            let different_columns = (a.left - b.left).abs() > 4 || (a.right - b.right).abs() > 4;
            if (hull.width() > 384 || hull.height() > 320) && different_columns {
                continue;
            }
            if hull.area() * 4 > (a.area() + b.area()) * 7
                || patches
                    .iter()
                    .enumerate()
                    .any(|(k, &r)| k != i && k != j && hull.intersects(r))
            {
                continue;
            }
            patches[j] = hull;
            patches.remove(i);
            joined = true;
            break;
        }
        if !joined {
            i += 1;
        }
    }
    patches
}

fn flush_columns(columns: &[(usize, usize)], band_y: usize, gap: usize, patches: &mut Vec<Patch>) {
    let mut run: Option<Patch> = None;
    for (x, &(first, last)) in columns.iter().enumerate() {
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
}
