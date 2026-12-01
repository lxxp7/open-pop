//! Dedicated rasterizer for the spectrum wave (fill under the curve).

#![allow(
    clippy::needless_range_loop,
    clippy::chunks_exact_to_as_chunks,
    clippy::too_many_arguments
)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Proj {
    pub off: isize,
    pub sm: isize,
    pub sy: isize,
}

pub fn sample_curve(pts: &[(f32, f32)], out: &mut Vec<(f32, f32)>) {
    out.clear();
    let Some(&first) = pts.first() else { return };
    out.push(first);
    for pair in pts.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let k = ((7.5 * dy.abs()).sqrt().ceil() as usize).clamp(6, 96);
        for i in 1..=k {
            let t = i as f32 / k as f32;
            let t2 = t * t;
            out.push((
                x0 + dx * (1.5 * t - 1.5 * t2 + t2 * t),
                y0 + dy * (3.0 * t2 - 2.0 * t2 * t),
            ));
        }
    }
}

pub fn fill_under(
    data: &mut [u8],
    proj: Proj,
    poly: &[(f32, f32)],
    lw: usize,
    lh: usize,
    lut: &[[u8; 4]],
) {
    if poly.len() < 2 || lut.len() < lh {
        return;
    }
    let mut j = 0usize;
    let last = poly.len() - 2;
    let top_at = |j: &mut usize, x: f32| -> f32 {
        while *j < last && poly[*j + 1].0 < x {
            *j += 1;
        }
        let (a, b) = (poly[*j], poly[*j + 1]);
        let dx = b.0 - a.0;
        if dx <= 1e-6 {
            return b.1.max(a.1);
        }
        let t = ((x - a.0) / dx).clamp(0.0, 1.0);
        a.1 + (b.1 - a.1) * t
    };
    let lhf = lh as f32;
    for m in 0..lw {
        let mut yk = [0.0f32; 4];
        for (k, y) in yk.iter_mut().enumerate() {
            *y = top_at(&mut j, m as f32 + (k as f32 + 0.5) * 0.25).clamp(0.0, lhf);
        }
        let ymin = yk.iter().copied().fold(f32::MAX, f32::min);
        let ymax = yk.iter().copied().fold(0.0f32, f32::max);
        let y_start = ymin.floor() as usize;
        let y_full = (ymax.ceil() as usize).min(lh);
        let base = proj.off + m as isize * proj.sm;

        for y in y_start..y_full {
            let top = y as f32;
            let cov = yk
                .iter()
                .map(|&yt| (top + 1.0 - yt).clamp(0.0, 1.0))
                .sum::<f32>()
                * 0.25;
            if cov <= 0.0 {
                continue;
            }
            let c = lut[y];
            let px = [
                (c[0] as f32 * cov + 0.5) as u8,
                (c[1] as f32 * cov + 0.5) as u8,
                (c[2] as f32 * cov + 0.5) as u8,
                (c[3] as f32 * cov + 0.5) as u8,
            ];
            let i = (base + y as isize * proj.sy) as usize * 4;
            data[i..i + 4].copy_from_slice(&px);
        }
        if proj.sy == 1 {
            let i0 = (base + y_full as isize) as usize * 4;
            let n = lh - y_full.min(lh);
            for (d, c) in data[i0..i0 + n * 4]
                .chunks_exact_mut(4)
                .zip(&lut[y_full..lh])
            {
                d.copy_from_slice(c);
            }
        } else {
            for y in y_full..lh {
                let i = (base + y as isize * proj.sy) as usize * 4;
                data[i..i + 4].copy_from_slice(&lut[y]);
            }
        }
    }
}

#[derive(Default)]
pub struct StrokeScratch {
    cov: Vec<u8>,
    touched: Vec<(u32, u16)>,
}

#[inline(always)]
fn div255(x: u32) -> u32 {
    let x = x + 1;
    (x + (x >> 8)) >> 8
}

pub fn stroke_polyline(
    data: &mut [u8],
    proj: Proj,
    poly: &[(f32, f32)],
    lw: usize,
    lh: usize,
    r: f32,
    colors: &[[u8; 4]],
    scratch: &mut StrokeScratch,
) {
    if poly.len() < 2 || colors.len() < lw {
        return;
    }
    if scratch.cov.len() != data.len() / 4 {
        scratch.cov = vec![0; data.len() / 4];
    }
    scratch.touched.clear();
    let pad = r + 1.0;
    for seg in poly.windows(2) {
        let ((ax, ay), (bx, by)) = (seg[0], seg[1]);
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = dx * dx + dy * dy;
        let m0 = ((ax.min(bx) - pad).floor().max(0.0)) as usize;
        let m1 = (((ax.max(bx) + pad).ceil()).min(lw as f32)) as usize;
        let y0 = ((ay.min(by) - pad).floor().max(0.0)) as usize;
        let y1 = (((ay.max(by) + pad).ceil()).min(lh as f32)) as usize;
        for m in m0..m1 {
            let px = m as f32 + 0.5 - ax;
            let base = proj.off + m as isize * proj.sm;
            for y in y0..y1 {
                let py = y as f32 + 0.5 - ay;
                let t = if len2 > 1e-9 {
                    ((px * dx + py * dy) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let (ex, ey) = (px - t * dx, py - t * dy);
                let d = (ex * ex + ey * ey).sqrt();
                let c = ((r - d + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                if c == 0 {
                    continue;
                }
                let i = (base + y as isize * proj.sy) as usize;
                let cur = scratch.cov[i];
                if cur == 0 {
                    scratch.touched.push((i as u32, m as u16));
                }
                if c > cur {
                    scratch.cov[i] = c;
                }
            }
        }
    }
    for &(i, m) in &scratch.touched {
        let i = i as usize;
        let c = scratch.cov[i] as u32;
        scratch.cov[i] = 0;
        let col = colors[m as usize];
        let ia = 255 - div255(col[3] as u32 * c);
        let d = &mut data[i * 4..i * 4 + 4];
        for k in 0..4 {
            d[k] = (div255(col[k] as u32 * c) + div255(d[k] as u32 * ia)).min(255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_x_monotone_and_hit_endpoints() {
        let pts = [(0.0, 100.0), (10.0, 20.0), (20.0, 90.0)];
        let mut out = Vec::new();
        sample_curve(&pts, &mut out);
        assert_eq!(out.first(), Some(&(0.0, 100.0)));
        let l = out.last().unwrap();
        assert!((l.0 - 20.0).abs() < 1e-4 && (l.1 - 90.0).abs() < 1e-3);
        assert!(out.windows(2).all(|w| w[1].0 >= w[0].0));
    }

    #[test]
    fn fills_below_flat_line_up_orientation() {
        let (w, h) = (8usize, 10usize);
        let mut poly = Vec::new();
        sample_curve(&[(0.0, 4.5), (8.0, 4.5)], &mut poly);
        let lut = vec![[200, 100, 50, 255]; h];
        let mut data = vec![0u8; w * h * 4];
        let proj = Proj {
            off: 0,
            sm: 1,
            sy: w as isize,
        };
        fill_under(&mut data, proj, &poly, w, h, &lut);
        let px = |x: usize, y: usize| &data[(y * w + x) * 4..(y * w + x) * 4 + 4];
        assert_eq!(px(3, 2), &[0, 0, 0, 0]);
        assert_eq!(px(3, 4)[3], 128);
        assert_eq!(px(3, 5), &[200, 100, 50, 255]);
        assert_eq!(px(3, 9), &[200, 100, 50, 255]);
    }

    #[test]
    fn stroke_covers_line_and_resets_scratch() {
        let (w, h) = (16usize, 12usize);
        let mut poly = Vec::new();
        sample_curve(&[(0.0, 6.0), (16.0, 6.0)], &mut poly);
        let colors = vec![[255, 0, 0, 255]; w];
        let mut data = vec![0u8; w * h * 4];
        let proj = Proj {
            off: 0,
            sm: 1,
            sy: w as isize,
        };
        let mut sc = StrokeScratch::default();
        stroke_polyline(&mut data, proj, &poly, w, h, 1.0, &colors, &mut sc);
        let a = |d: &[u8], x: usize, y: usize| d[(y * w + x) * 4 + 3];
        assert_eq!(a(&data, 8, 5), 255);
        assert_eq!(a(&data, 8, 6), 255);
        assert_eq!(a(&data, 8, 3), 0);
        assert_eq!(a(&data, 8, 9), 0);
        assert!(sc.cov.iter().all(|&c| c == 0));
        stroke_polyline(&mut data, proj, &poly, w, h, 1.0, &colors, &mut sc);
        assert_eq!(a(&data, 8, 5), 255);
    }

    #[test]
    fn left_projection_is_contiguous_rows() {
        let (w, h) = (6usize, 4usize);
        let mut poly = Vec::new();
        sample_curve(&[(0.0, 2.0), (4.0, 2.0)], &mut poly);
        let lut = vec![[9, 9, 9, 255]; w];
        let mut data = vec![0u8; w * h * 4];
        let proj = Proj {
            off: 0,
            sm: w as isize,
            sy: 1,
        };
        fill_under(&mut data, proj, &poly, h, w, &lut);
        for row in 0..h {
            assert_eq!(data[(row * w + 1) * 4 + 3], 0);
            assert_eq!(data[(row * w + 2) * 4 + 3], 255);
            assert_eq!(data[(row * w + 5) * 4 + 3], 255);
        }
    }
}
