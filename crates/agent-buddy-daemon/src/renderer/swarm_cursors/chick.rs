//! The artwork has one flat cel per pose. Fit the lower silhouette once
//! during decode. Keep the face, headset, height and cell anchors fixed.
use super::sprites::DecodedSprite;
use std::sync::LazyLock;

pub(super) static ACTIVE: LazyLock<bool> = LazyLock::new(|| {
    agent_buddy_protocol::config_env("AGENT_BUDDY_CHICK_BODY")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("active"))
});

pub(super) enum Shape {
    Portrait,
    Duck,
}

pub(super) fn still(key: &str, shape: Shape, bytes: &[u8]) -> Option<DecodedSprite> {
    let mut image =
        super::sprites::decode_png_bytes(bytes, agent_buddy_protocol::skin::MAX_SPRITE_DIM)?;
    if key == "chick" && *ACTIVE && image.width == 256 && image.height == 256 {
        shape.fit(&mut image, 256);
    }
    Some(image)
}

impl Shape {
    // Cell-local inverse sampling avoids spilling pixels into adjacent poses.
    // Interpolate premultiplied colors, then return the renderer's straight RGBA.
    pub(super) fn fit(self, image: &mut DecodedSprite, cell: usize) {
        let start = match self {
            Self::Portrait => 0.73,
            Self::Duck => 0.54,
        };
        let stride = image.width as usize * 4;
        let mut src = vec![0u8; cell * 4];
        let center = (cell - 1) as f32 / 2.0;
        for (y, row) in image.rgba.chunks_exact_mut(stride).enumerate() {
            let t = (((y % cell) as f32 / cell as f32 - start) / 0.16).clamp(0.0, 1.0);
            if t == 0.0 {
                continue;
            }
            let width = 1.0 - 0.15 * t * t * (3.0 - 2.0 * t);
            for tile in row.chunks_exact_mut(cell * 4) {
                src.copy_from_slice(tile);
                for (x, out) in tile.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let u = center + (x as f32 - center) / width;
                    if !(0.0..(cell - 1) as f32).contains(&u) {
                        out.fill(0);
                        continue;
                    }
                    let p = &src[u as usize * 4..];
                    let a = p[3] as f32 * (1.0 - u.fract());
                    let b = p[7] as f32 * u.fract();
                    let alpha = a + b;
                    if alpha < 0.5 {
                        out.fill(0);
                        continue;
                    }
                    for i in 0..3 {
                        out[i] = ((p[i] as f32 * a + p[i + 4] as f32 * b) / alpha).round() as u8;
                    }
                    out[3] = alpha.round() as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_shapes_keep_head_and_height_and_narrow_each_cell_independently() {
        for shape in [Shape::Portrait, Shape::Duck] {
            let mut image = DecodedSprite {
                width: 256,
                height: 256,
                rgba: vec![0; 256 * 256 * 4],
            };
            for (i, pixel) in image.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let x = i % 256;
                let y = i / 256;
                if (14..114).contains(&(x % 128)) {
                    pixel.copy_from_slice(&[(x / 128) as u8 * 255, (y / 128) as u8 * 255, 77, 255]);
                } else {
                    pixel.copy_from_slice(&[222, 222, 222, 0]);
                }
            }
            let before = image.rgba.clone();
            shape.fit(&mut image, 128);
            for (y, row) in image.rgba.as_chunks::<1024>().0.iter().enumerate() {
                if y % 128 <= 69 {
                    assert_eq!(row.as_slice(), &before[y * 1024..][..1024]);
                }
                for (x, tile) in row.as_chunks::<512>().0.iter().enumerate() {
                    let mut coverage = 0;
                    for p in tile.as_chunks::<4>().0.iter().filter(|p| p[3] != 0) {
                        assert_eq!(p[..3], [x as u8 * 255, (y / 128) as u8 * 255, 77]);
                        coverage += p[3] as i32;
                    }
                    if y % 128 == 120 {
                        assert!((coverage - 85 * 255).abs() < 128);
                    }
                }
            }
        }
    }
}
