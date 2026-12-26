//! Conversions between RGBA frames and the YUV 4:2:0 buffers hardware
//! codecs work with. Kept platform independent so it is tested on desktop.

use editor_core::Frame;
use rayon::prelude::*;

/// Where one plane of a picture lies in a decoder's output buffer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plane {
    /// The plane's first byte.
    pub offset: usize,
    /// Bytes from one sample to the next, and from one row to the next.
    pub step: usize,
    pub row: usize,
}

/// The colours the numbers of a video stand for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Matrix {
    Bt601,
    Bt709,
    Bt2020,
}

/// Describes a decoder's 4:2:0 output buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct YuvLayout {
    /// Visible picture size.
    pub width: usize,
    pub height: usize,
    /// Offset of the visible picture inside the planes, in pixels.
    pub crop_left: usize,
    pub crop_top: usize,
    /// Y, U and V. The two colour planes have a sample for every 2 x 2 pixels.
    pub planes: [Plane; 3],
    pub matrix: Matrix,
    /// The numbers use all of 0 to 255 instead of 16 to 235.
    pub full_range: bool,
}

impl YuvLayout {
    /// A buffer with a luma plane of `stride` bytes per row and `slice_height`
    /// rows, followed by one plane of UV pairs (`semi_planar`, NV12) or by a U
    /// and a V plane (I420).
    pub fn plain(width: usize, height: usize, stride: usize, slice_height: usize, semi_planar: bool) -> Self {
        let luma = stride * slice_height;
        let half = stride.div_ceil(2);
        let (step, row, v) = if semi_planar { (2, stride, luma + 1) } else { (1, half, luma + half * slice_height.div_ceil(2)) };
        YuvLayout {
            width,
            height,
            crop_left: 0,
            crop_top: 0,
            planes: [Plane { offset: 0, step: 1, row: stride }, Plane { offset: luma, step, row }, Plane { offset: v, step, row }],
            matrix: Self::usual_matrix(width, height),
            full_range: false,
        }
    }

    /// What videos of this size use when they do not say.
    pub fn usual_matrix(width: usize, height: usize) -> Matrix {
        if height >= 720 || width >= 1280 {
            Matrix::Bt709
        } else {
            Matrix::Bt601
        }
    }

    /// Reads the planes from the description Android gives with a picture
    /// (`MediaImage2` in its sources, what `MediaCodec.getOutputImage` goes
    /// by): kind, number of planes, width, height, bits, bits in memory, then
    /// offset, column step, row step and the two subsamplings of each plane.
    pub fn planes_from_description(bytes: &[u8]) -> Option<[Plane; 3]> {
        let word = |i: usize| Some(u32::from_ne_bytes(bytes.get(i * 4..i * 4 + 4)?.try_into().ok()?));
        const YUV: u32 = 1;
        if word(0)? != YUV || word(1)? < 3 {
            return None;
        }
        // The upper byte of samples that take two holds what is needed.
        let upper = if word(5)? > 8 { 1 } else { 0 };
        let mut planes = [Plane::default(); 3];
        for (i, plane) in planes.iter_mut().enumerate() {
            let at = 6 + i * 5;
            let (step, row) = (word(at + 1)? as i32, word(at + 2)? as i32);
            let halved = if i == 0 { 1 } else { 2 };
            if step <= 0 || row <= 0 || word(at + 3)? != halved || word(at + 4)? != halved {
                return None;
            }
            *plane = Plane { offset: word(at)? as usize + upper, step: step as usize, row: row as usize };
        }
        Some(planes)
    }

    /// What luma, V for red, U and V for green, and U for blue are multiplied
    /// by, times 256.
    fn factors(&self) -> [i32; 5] {
        let (kr, kb) = match self.matrix {
            Matrix::Bt601 => (0.299, 0.114),
            Matrix::Bt709 => (0.2126, 0.0722),
            Matrix::Bt2020 => (0.2627, 0.0593),
        };
        let kg = 1.0 - kr - kb;
        let (luma, chroma) = if self.full_range { (1.0, 1.0) } else { (255.0 / 219.0, 255.0 / 224.0) };
        let (red, blue) = (2.0 * (1.0 - kr) * chroma, 2.0 * (1.0 - kb) * chroma);
        [luma, red, blue * kb / kg, red * kr / kg, blue].map(|v: f64| (v * 256.0).round() as i32)
    }
}

/// Converts a decoder buffer to an upright RGBA frame of `out_w` x `out_h`.
/// `rotation` is the clockwise rotation (0, 90, 180, 270) needed for display.
pub fn yuv_to_rgba(data: &[u8], l: &YuvLayout, rotation: u32, out_w: u32, out_h: u32) -> Frame {
    let mut frame = Frame::new(out_w, out_h);
    if l.width == 0 || l.height == 0 || out_w == 0 || out_h == 0 {
        return frame;
    }
    let (w, h) = (out_w as usize, out_h as usize);
    let [luma, rv, gu, gv, bu] = l.factors();
    let black = if l.full_range { 0 } else { 16 };
    let [py, pu, pv] = l.planes;
    let rotation = rotation % 360;
    let turned = matches!(rotation, 90 | 270);
    // Every column of the result belongs to one column of the buffer (or one
    // row, when turned) and every row to one row, so what they add to the
    // position in it is worked out once.
    let across = |i: usize, n: usize, len: usize| i * len / n;
    let column = |x: usize| match rotation {
        90 => across(w - 1 - x, w, l.height),
        180 => across(w - 1 - x, w, l.width),
        270 => across(x, w, l.height),
        _ => across(x, w, l.width),
    };
    let line = |y: usize| match rotation {
        90 => across(y, h, l.width),
        180 => across(h - 1 - y, h, l.height),
        270 => across(h - 1 - y, h, l.width),
        _ => across(y, h, l.height),
    };
    // What a position along the buffer's rows, or down its columns, adds.
    let along = |p: Plane, x: usize| x * p.step;
    let down = |p: Plane, y: usize| y * p.row;
    let of_column = |p: Plane, s: usize, half: usize| if turned { down(p, (s + l.crop_top) / half) } else { along(p, (s + l.crop_left) / half) };
    let of_line = |p: Plane, s: usize, half: usize| p.offset + if turned { along(p, (s + l.crop_left) / half) } else { down(p, (s + l.crop_top) / half) };
    // Made much smaller, the light of four pixels spread over each new one is
    // averaged: with only one of them, fine lines flicker.
    let (columns, lines) = if turned { (l.height, l.width) } else { (l.width, l.height) };
    let (jump_x, jump_y) = if columns >= w * 2 && lines >= h * 2 { (columns / w / 2, lines / h / 2) } else { (0, 0) };
    let xs: Vec<[usize; 4]> = (0..w)
        .map(|x| {
            let s = column(x);
            [of_column(py, s, 1), of_column(py, (s + jump_x).min(columns - 1), 1), of_column(pu, s, 2), of_column(pv, s, 2)]
        })
        .collect();
    let at = |i: usize| data.get(i).copied().unwrap_or(128) as i32;
    frame.data.par_chunks_exact_mut(w * 4).with_min_len(24).enumerate().for_each(|(y, row)| {
        let s = line(y);
        let (y0, y1) = (of_line(py, s, 1), of_line(py, (s + jump_y).min(lines - 1), 1));
        let (u, v) = (of_line(pu, s, 2), of_line(pv, s, 2));
        for (px, x) in row.chunks_exact_mut(4).zip(&xs) {
            let light = if jump_x > 0 { (at(y0 + x[0]) + at(y0 + x[1]) + at(y1 + x[0]) + at(y1 + x[1]) + 2) >> 2 } else { at(y0 + x[0]) };
            let c = luma * (light - black) + 128;
            let (d, e) = (at(u + x[2]) - 128, at(v + x[3]) - 128);
            px[0] = ((c + rv * e) >> 8).clamp(0, 255) as u8;
            px[1] = ((c - gu * d - gv * e) >> 8).clamp(0, 255) as u8;
            px[2] = ((c + bu * d) >> 8).clamp(0, 255) as u8;
        }
    });
    frame
}

/// Writes an RGBA frame as BT.709 limited range NV12 into `out`, whose luma
/// plane has `stride` bytes per row and `slice_height` rows. Returns the
/// number of bytes used, or `None` if `out` is too small.
pub fn rgba_to_nv12(frame: &Frame, stride: usize, slice_height: usize, out: &mut [u8]) -> Option<usize> {
    let (w, h) = (frame.width as usize, frame.height as usize);
    let (stride, slice_height) = (stride.max(w), slice_height.max(h));
    let need = stride * slice_height + stride * h.div_ceil(2);
    if out.len() < need || w == 0 || h == 0 {
        return None;
    }
    let src = &frame.data;
    let (luma, chroma) = out[..need].split_at_mut(stride * slice_height);
    luma.par_chunks_mut(stride).take(h).enumerate().for_each(|(y, row)| {
        for (o, p) in row.iter_mut().zip(src[y * w * 4..(y + 1) * w * 4].chunks_exact(4)) {
            let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
            *o = (((47 * r + 157 * g + 16 * b + 128) >> 8) + 16) as u8;
        }
    });
    chroma.par_chunks_mut(stride).enumerate().for_each(|(cy, row)| {
        let y0 = cy * 2;
        let y1 = (y0 + 1).min(h - 1);
        for cx in 0..w.div_ceil(2) {
            let x0 = cx * 2;
            let x1 = (x0 + 1).min(w - 1);
            // Average the 2x2 block.
            let (mut r, mut g, mut b) = (0i32, 0i32, 0i32);
            for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                let i = (y * w + x) * 4;
                r += src[i] as i32;
                g += src[i + 1] as i32;
                b += src[i + 2] as i32;
            }
            let (r, g, b) = (r / 4, g / 4, b / 4);
            if let Some(uv) = row.get_mut(cx * 2..cx * 2 + 2) {
                uv[0] = (((-26 * r - 87 * g + 112 * b + 128) >> 8) + 128) as u8;
                uv[1] = (((112 * r - 102 * g - 10 * b + 128) >> 8) + 128) as u8;
            }
        }
    });
    Some(need)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Left half red, right half blue, with a green top-left corner.
    fn picture(w: u32, h: u32) -> Frame {
        let mut f = Frame::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let c = if x < w / 4 && y < h / 4 {
                    [0, 255, 0]
                } else if x < w / 2 {
                    [255, 0, 0]
                } else {
                    [0, 0, 255]
                };
                let i = ((y * w + x) * 4) as usize;
                f.data[i..i + 3].copy_from_slice(&c);
            }
        }
        f
    }

    fn close(a: [u8; 4], b: [u8; 3]) -> bool {
        (0..3).all(|i| (a[i] as i32 - b[i] as i32).abs() <= 6)
    }

    fn nv12_to_i420(nv12: &[u8], stride: usize, slice: usize, h: usize) -> Vec<u8> {
        let mut out = nv12[..stride * slice].to_vec();
        let uv = &nv12[stride * slice..];
        let rows = slice / 2;
        let mut u = vec![128u8; (stride / 2) * rows];
        let mut v = u.clone();
        for y in 0..h / 2 {
            for x in 0..stride / 2 {
                u[y * (stride / 2) + x] = uv[y * stride + x * 2];
                v[y * (stride / 2) + x] = uv[y * stride + x * 2 + 1];
            }
        }
        out.extend(u);
        out.extend(v);
        out
    }

    #[test]
    fn round_trip_with_padding_and_both_layouts() {
        let (w, h) = (1280usize, 720usize);
        let src = picture(w as u32, h as u32);
        // Encoder style buffer with padded stride and slice height.
        let (stride, slice) = (1344, 736);
        let mut buf = vec![0u8; stride * slice * 3 / 2];
        let used = rgba_to_nv12(&src, stride, slice, &mut buf).unwrap();
        assert_eq!(used, stride * slice + stride * h / 2);
        assert!(rgba_to_nv12(&src, stride, slice, &mut buf[..100]).is_none());

        let i420 = nv12_to_i420(&buf, stride, slice, h);
        for (data, semi_planar) in [(&buf, true), (&i420, false)] {
            let layout = YuvLayout::plain(w, h, stride, slice, semi_planar);
            let back = yuv_to_rgba(data, &layout, 0, w as u32, h as u32);
            assert!(close(back.pixel(100, 100), [0, 255, 0]), "{:?}", back.pixel(100, 100));
            assert!(close(back.pixel(500, 400), [255, 0, 0]), "{:?}", back.pixel(500, 400));
            assert!(close(back.pixel(1000, 400), [0, 0, 255]), "{:?}", back.pixel(1000, 400));
        }
    }

    #[test]
    fn rotation_and_scaling() {
        let (w, h) = (1280usize, 720usize);
        let src = picture(w as u32, h as u32);
        let mut buf = vec![0u8; w * h * 3 / 2];
        rgba_to_nv12(&src, w, h, &mut buf).unwrap();
        let layout = YuvLayout::plain(w, h, w, h, true);

        // 90 degrees clockwise: the green top-left corner moves to the top
        // right, red (left half) ends up on top, blue at the bottom.
        let r = yuv_to_rgba(&buf, &layout, 90, 360, 640);
        assert_eq!((r.width, r.height), (360, 640));
        assert!(close(r.pixel(340, 20), [0, 255, 0]), "{:?}", r.pixel(340, 20));
        assert!(close(r.pixel(60, 200), [255, 0, 0]));
        assert!(close(r.pixel(180, 500), [0, 0, 255]));

        // 180: green in the bottom right.
        let r = yuv_to_rgba(&buf, &layout, 180, 640, 360);
        assert!(close(r.pixel(620, 340), [0, 255, 0]));
        assert!(close(r.pixel(100, 100), [0, 0, 255]));

        // 270 clockwise: green in the bottom left.
        let r = yuv_to_rgba(&buf, &layout, 270, 360, 640);
        assert!(close(r.pixel(20, 620), [0, 255, 0]));
        assert!(close(r.pixel(180, 100), [0, 0, 255]));
    }

    /// The bytes Android describes a picture with.
    fn description(kind: u32, bits: u32, planes: [[u32; 5]; 3]) -> Vec<u8> {
        let head = [kind, 3, 1280, 720, 8, bits];
        head.iter().chain(planes.iter().flatten()).chain(&[0; 5]).flat_map(|v| v.to_ne_bytes()).collect()
    }

    #[test]
    fn planes_as_described() {
        let (w, h) = (1280usize, 720usize);
        let mut nv12 = vec![0u8; w * h * 3 / 2];
        rgba_to_nv12(&picture(w as u32, h as u32), w, h, &mut nv12).unwrap();
        let (n, half) = ((w * h) as u32, (w / 2) as u32);
        let y = [0, 1, w as u32, 1, 1];
        // V before U, as many phones have it.
        let mut nv21 = nv12.clone();
        nv21[w * h..].chunks_exact_mut(2).for_each(|uv| uv.swap(0, 1));
        // Ten bits in the upper part of two bytes.
        let p010: Vec<u8> = nv12.iter().flat_map(|v| [0x40, *v]).collect();
        let cases = [
            (nv12_to_i420(&nv12, w, h, h), 8, [y, [n, 1, half, 2, 2], [n + n / 4, 1, half, 2, 2]]),
            (nv21, 8, [y, [n + 1, 2, w as u32, 2, 2], [n, 2, w as u32, 2, 2]]),
            (p010, 16, [[0, 2, 2 * w as u32, 1, 1], [2 * n, 4, 2 * w as u32, 2, 2], [2 * n + 2, 4, 2 * w as u32, 2, 2]]),
        ];
        for (data, bits, planes) in cases {
            let planes = YuvLayout::planes_from_description(&description(1, bits, planes)).unwrap();
            let layout = YuvLayout { planes, ..YuvLayout::plain(w, h, w, h, true) };
            let back = yuv_to_rgba(&data, &layout, 0, w as u32, h as u32);
            assert!(close(back.pixel(100, 100), [0, 255, 0]), "{bits} {:?}", back.pixel(100, 100));
            assert!(close(back.pixel(500, 400), [255, 0, 0]), "{bits} {:?}", back.pixel(500, 400));
            assert!(close(back.pixel(1000, 400), [0, 0, 255]), "{bits} {:?}", back.pixel(1000, 400));
        }
        // Not a picture this can read.
        assert_eq!(YuvLayout::planes_from_description(&description(0, 8, [y; 3])), None);
        assert_eq!(YuvLayout::planes_from_description(&description(1, 8, [y; 3])), None);
        assert_eq!(YuvLayout::planes_from_description(&[1, 0, 0, 0]), None);
    }

    #[test]
    fn colours_as_described() {
        // Pure red in each kind of numbers.
        let pixel = |y: u8, u: u8, v: u8, matrix, full_range| {
            let layout = YuvLayout { matrix, full_range, ..YuvLayout::plain(2, 2, 2, 2, true) };
            yuv_to_rgba(&[y, y, y, y, u, v], &layout, 0, 2, 2).pixel(0, 0)
        };
        assert!(close(pixel(81, 90, 240, Matrix::Bt601, false), [255, 0, 0]));
        assert!(close(pixel(76, 85, 255, Matrix::Bt601, true), [255, 0, 0]));
        assert!(close(pixel(63, 102, 240, Matrix::Bt709, false), [255, 0, 0]));
        assert!(close(pixel(74, 97, 240, Matrix::Bt2020, false), [255, 0, 0]));
        assert!(close(pixel(255, 128, 128, Matrix::Bt709, true), [255, 255, 255]));
        assert!(close(pixel(16, 128, 128, Matrix::Bt709, false), [0, 0, 0]));
    }
}
