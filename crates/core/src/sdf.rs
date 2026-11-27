//! Signed distances to simple shapes, used to draw shape layers and to cut
//! masks out of clips. Points are relative to the shape's centre, in pixels
//! with y pointing down; the result is in pixels too: negative inside,
//! positive outside, zero on the outline.
//!
//! Shapes that are not exact in every proportion (stars, hearts) are worked
//! out in a unit box and scaled back, which keeps their edges smooth enough
//! for anti-aliasing even when stretched.

/// Distance from `p` to a rectangle with half sizes `half`.
pub fn rect(p: [f32; 2], half: [f32; 2]) -> f32 {
    let q = [p[0].abs() - half[0], p[1].abs() - half[1]];
    q[0].max(0.0).hypot(q[1].max(0.0)) + q[0].max(q[1]).min(0.0)
}

/// A rectangle with corners rounded by `radius` pixels.
pub fn rounded(p: [f32; 2], half: [f32; 2], radius: f32) -> f32 {
    let r = radius.min(half[0]).min(half[1]).max(0.0);
    rect(p, [half[0] - r, half[1] - r]) - r
}

/// An ellipse filling a box with half sizes `half` (a close approximation
/// of the true distance, exact for circles).
pub fn ellipse(p: [f32; 2], half: [f32; 2]) -> f32 {
    let (a, b) = (half[0].max(1e-3), half[1].max(1e-3));
    if (a - b).abs() < 1e-3 {
        return p[0].hypot(p[1]) - a;
    }
    let k1 = (p[0] / a).hypot(p[1] / b);
    let k2 = (p[0] / (a * a)).hypot(p[1] / (b * b));
    if k2 < 1e-9 {
        return -a.min(b);
    }
    k1 * (k1 - 1.0) / k2
}

/// An isosceles triangle with its tip at the origin, its base `q[1]`
/// further along +y and half as wide as `q[0]`.
fn triangle_tip(p: [f32; 2], q: [f32; 2]) -> f32 {
    let px = p[0].abs();
    let py = p[1];
    let qq = q[0] * q[0] + q[1] * q[1];
    let t = ((px * q[0] + py * q[1]) / qq).clamp(0.0, 1.0);
    let a = [px - q[0] * t, py - q[1] * t];
    let u = (px / q[0]).clamp(0.0, 1.0);
    let b = [px - q[0] * u, py - q[1]];
    let s = -q[1].signum();
    let da = (a[0] * a[0] + a[1] * a[1], s * (px * q[1] - py * q[0]));
    let db = (b[0] * b[0] + b[1] * b[1], s * (py - q[1]));
    let d = (da.0.min(db.0), da.1.min(db.1));
    -d.0.sqrt() * d.1.signum()
}

/// A triangle filling the box, pointing up.
pub fn triangle(p: [f32; 2], half: [f32; 2]) -> f32 {
    triangle_tip([p[0], p[1] + half[1]], [half[0], 2.0 * half[1]])
}

/// A five pointed star filling the box, pointing up.
pub fn star(p: [f32; 2], half: [f32; 2]) -> f32 {
    // The star's own extent: tips at y = 1 (up) and -cos 36°, x = ±sin 72°.
    const W: f32 = 0.951_056_5;
    const H: f32 = 0.904_508_5;
    let (hw, hh) = (half[0].max(1e-3), half[1].max(1e-3));
    let x = p[0] / hw * W;
    let y = -p[1] / hh * H + (1.0 - H);
    star_unit([x, y], 1.0, 0.45) * (hw / W).min(hh / H)
}

fn star_unit(p: [f32; 2], r: f32, rf: f32) -> f32 {
    let k1 = [0.809_017, -0.587_785_25];
    let k2 = [-k1[0], k1[1]];
    let mut p = [p[0].abs(), p[1]];
    let d1 = (k1[0] * p[0] + k1[1] * p[1]).max(0.0);
    p = [p[0] - 2.0 * d1 * k1[0], p[1] - 2.0 * d1 * k1[1]];
    let d2 = (k2[0] * p[0] + k2[1] * p[1]).max(0.0);
    p = [p[0] - 2.0 * d2 * k2[0], p[1] - 2.0 * d2 * k2[1]];
    p[0] = p[0].abs();
    p[1] -= r;
    let ba = [rf * -k1[1], rf * k1[0] - 1.0];
    let h = ((p[0] * ba[0] + p[1] * ba[1]) / (ba[0] * ba[0] + ba[1] * ba[1])).clamp(0.0, r);
    let (dx, dy) = (p[0] - ba[0] * h, p[1] - ba[1] * h);
    dx.hypot(dy) * (p[1] * ba[0] - p[0] * ba[1]).signum()
}

/// A heart filling the box, its point at the bottom.
pub fn heart(p: [f32; 2], half: [f32; 2]) -> f32 {
    // The unit heart spans x = ±0.6036 and y = 0 (point) .. 1.1036.
    const W: f32 = 0.603_553_4;
    const H: f32 = 0.551_776_7;
    let (hw, hh) = (half[0].max(1e-3), half[1].max(1e-3));
    let x = p[0] / hw * W;
    let y = -p[1] / hh * H + H;
    heart_unit([x, y]) * (hw / W).min(hh / H)
}

fn heart_unit(p: [f32; 2]) -> f32 {
    let x = p[0].abs();
    let y = p[1];
    if y + x > 1.0 {
        return (x - 0.25).hypot(y - 0.75) - std::f32::consts::SQRT_2 / 4.0;
    }
    let a = x * x + (y - 1.0) * (y - 1.0);
    let m = 0.5 * (x + y).max(0.0);
    let b = (x - m) * (x - m) + (y - m) * (y - m);
    a.min(b).sqrt() * (x - y).signum()
}

/// An arrow pointing right, filling the box.
pub fn arrow(p: [f32; 2], half: [f32; 2]) -> f32 {
    let (hw, hh) = (half[0].max(1e-3), half[1].max(1e-3));
    let head = (hh * 1.6).min(hw * 1.2);
    let shaft_half = [((2.0 * hw - head) / 2.0).max(0.0), hh * 0.38];
    let shaft = rect([p[0] + hw - shaft_half[0], p[1]], shaft_half);
    // The head: a triangle with its tip at the right edge, pointing right.
    let tip = triangle_tip([p[1], hw - p[0]], [hh, head]);
    shaft.min(tip)
}

/// A straight line along the box's width, `thickness` pixels thick, with
/// round ends.
pub fn line(p: [f32; 2], half: [f32; 2], thickness: f32) -> f32 {
    let x = p[0].clamp(-half[0], half[0]);
    (p[0] - x).hypot(p[1]) - thickness / 2.0
}

/// How much of a pixel at distance `d` is covered, with `soft` pixels of
/// smoothing (1 for a crisp, anti-aliased edge).
#[inline]
pub fn coverage(d: f32, soft: f32) -> f32 {
    (0.5 - d / soft.max(1.0)).clamp(0.0, 1.0)
}

/// Turns `p` by `-degrees` (into a shape's own axes) given the shape's
/// rotation as `(sin, cos)`.
#[inline]
pub fn unrotate(p: [f32; 2], sin: f32, cos: f32) -> [f32; 2] {
    [p[0] * cos + p[1] * sin, -p[0] * sin + p[1] * cos]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside(d: f32) -> bool {
        d < 0.0
    }

    #[test]
    fn signs_and_edges() {
        let half = [40.0, 20.0];
        assert!((rect([0.0, 0.0], half) + 20.0).abs() < 1e-4);
        assert!((rect([50.0, 0.0], half) - 10.0).abs() < 1e-4);
        assert!(rounded([39.0, 19.0], half, 10.0) > 0.0, "corner is cut off");
        assert!(inside(rounded([30.0, 10.0], half, 10.0)));
        assert!((ellipse([30.0, 0.0], [30.0, 30.0])).abs() < 1e-4);
        assert!(inside(ellipse([0.0, 0.0], half)) && !inside(ellipse([39.0, 19.0], half)));
        // The triangle points up: wide at the bottom, narrow at the top.
        assert!(inside(triangle([30.0, 18.0], half)));
        assert!(!inside(triangle([30.0, -18.0], half)));
        assert!(inside(triangle([0.0, -15.0], half)));
        // Stars and hearts: inside in the middle, outside in the corners.
        for f in [star as fn([f32; 2], [f32; 2]) -> f32, heart] {
            assert!(inside(f([0.0, 0.0], [50.0, 50.0])));
            assert!(!inside(f([48.0, 48.0], [50.0, 50.0])));
        }
        // The heart's point is at the bottom, its lobes at the top.
        assert!(inside(heart([0.0, 45.0], [50.0, 50.0])));
        assert!(inside(heart([-25.0, -35.0], [50.0, 50.0])));
        assert!(!inside(heart([0.0, -48.0], [50.0, 50.0])));
        // The star's top tip reaches the top of the box.
        assert!(inside(star([0.0, -47.0], [50.0, 50.0])));
        // Arrow: the head is at the right, the shaft is thin.
        assert!(inside(arrow([35.0, 0.0], half)) && inside(arrow([-35.0, 0.0], half)));
        assert!(!inside(arrow([-35.0, 15.0], half)));
        assert!(inside(arrow([20.0, 10.0], half)));
        assert!(!inside(arrow([45.0, 0.0], half)));
        assert!(inside(line([0.0, 2.0], half, 6.0)) && !inside(line([0.0, 4.0], half, 6.0)));
        assert_eq!(coverage(-5.0, 1.0), 1.0);
        assert_eq!(coverage(5.0, 1.0), 0.0);
        assert!((coverage(0.0, 1.0) - 0.5).abs() < 1e-6);
    }
}
