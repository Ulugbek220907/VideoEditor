//! Conversions between RGBA frames and the YUV 4:2:0 buffers hardware
//! codecs work with. Kept platform independent so it is tested on desktop.

use editor_core::Frame;
use rayon::prelude::*;

/// Describes a decoder's 4:2:0 output buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct YuvLayout {
    /// Visible picture size.
    pub width: usize,
    pub height: usize,
    /// Bytes per row of the luma plane.
    pub stride: usize,
    /// Rows of the luma plane including padding.
    pub slice_height: usize,
    /// `true`: NV12 (one interleaved UV plane). `false`: I420 (U plane, then V).
    pub semi_planar: bool,
    /// Offset of the visible picture inside the buffer.
    pub crop_left: usize,
    pub crop_top: usize,
}

/// Converts a decoder buffer to an upright RGBA frame of `out_w` x `out_h`.
/// `rotation` is the clockwise rotation (0, 90, 180, 270) needed for display.
pub fn yuv_to_rgba(data: &[u8], l: &YuvLayout, rotation: u32, out_w: u32, out_h: u32) -> Frame {
    let mut frame = Frame::new(out_w, out_h);
    if l.width == 0 || l.height == 0 || out_w == 0 || out_h == 0 {
        return frame;
    }
    let (w, h) = (out_w as usize, out_h as usize);
    let y_size = l.stride * l.slice_height;
    let chroma_stride = if l.semi_planar { l.stride } else { l.stride / 2 };
    let v_offset = y_size + chroma_stride * (l.slice_height / 2);
    // HD video is BT.709, smaller is BT.601; both limited range.
    let (rv, gu, gv, bu) = if l.height >= 720 || l.width >= 1280 { (459, 55, 136, 541) } else { (409, 100, 208, 516) };
    let at = |i: usize| data.get(i).copied().unwrap_or(128) as i32;
    frame.data.par_chunks_exact_mut(w * 4).enumerate().for_each(|(y, row)| {
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            // Position in the unrotated source picture.
            let (sx, sy) = match rotation % 360 {
                90 => (y * l.width / h, (w - 1 - x) * l.height / w),
                180 => ((w - 1 - x) * l.width / w, (h - 1 - y) * l.height / h),
                270 => ((h - 1 - y) * l.width / h, x * l.height / w),
                _ => (x * l.width / w, y * l.height / h),
            };
            let (sx, sy) = (sx + l.crop_left, sy + l.crop_top);
            let c = at(sy * l.stride + sx) - 16;
            let (d, e) = if l.semi_planar {
                let i = y_size + (sy / 2) * chroma_stride + (sx / 2) * 2;
                (at(i) - 128, at(i + 1) - 128)
            } else {
                let i = (sy / 2) * chroma_stride + sx / 2;
                (at(y_size + i) - 128, at(v_offset + i) - 128)
            };
            let c = 298 * c + 128;
            px[0] = ((c + rv * e) >> 8).clamp(0, 255) as u8;
            px[1] = ((c - gu * d - gv * e) >> 8).clamp(0, 255) as u8;
            px[2] = ((c + bu * d) >> 8).clamp(0, 255) as u8;
            px[3] = 255;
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

        let layout = YuvLayout { width: w, height: h, stride, slice_height: slice, semi_planar: true, crop_left: 0, crop_top: 0 };
        let i420 = nv12_to_i420(&buf, stride, slice, h);
        for (data, layout) in [(&buf, layout), (&i420, YuvLayout { semi_planar: false, ..layout })] {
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
        let layout = YuvLayout { width: w, height: h, stride: w, slice_height: h, semi_planar: true, crop_left: 0, crop_top: 0 };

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
}
