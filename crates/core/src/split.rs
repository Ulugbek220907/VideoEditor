//! Split screens: several pictures side by side in one frame.

use crate::model::{Clip, Crop, Fit, Project, Transform};
use crate::motion::Motion;
use crate::Keys;

/// Ways to share the frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Split {
    Rows,
    Columns,
    LargeSmall,
    Corner,
    ThreeRows,
    ThreeColumns,
    OneOverTwo,
    OneBesideTwo,
    Four,
}

/// The place of one picture, as fractions of the frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cell {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

const fn cell(x: f32, y: f32, w: f32, h: f32) -> Cell {
    Cell { x, y, w, h }
}

impl Split {
    pub const ALL: [Split; 9] =
        [Split::Rows, Split::Columns, Split::Corner, Split::LargeSmall, Split::ThreeRows, Split::ThreeColumns, Split::OneOverTwo, Split::OneBesideTwo, Split::Four];

    /// The widest gap, as a part of the frame's shorter side.
    pub const MAX_GAP: f32 = 0.05;

    pub fn label(self) -> &'static str {
        match self {
            Split::Rows => "Two rows",
            Split::Columns => "Two columns",
            Split::LargeSmall => "Large and small",
            Split::Corner => "In the corner",
            Split::ThreeRows => "Three rows",
            Split::ThreeColumns => "Three columns",
            Split::OneOverTwo => "One over two",
            Split::OneBesideTwo => "One beside two",
            Split::Four => "Four",
        }
    }

    /// Where the pictures go in a frame of the shape `aspect` (width over
    /// height).
    pub fn cells(self, aspect: f32) -> Vec<Cell> {
        const T: f32 = 1.0 / 3.0;
        match self {
            Split::Rows => vec![cell(0.0, 0.0, 1.0, 0.5), cell(0.0, 0.5, 1.0, 0.5)],
            Split::Columns => vec![cell(0.0, 0.0, 0.5, 1.0), cell(0.5, 0.0, 0.5, 1.0)],
            Split::LargeSmall if aspect > 1.0 => vec![cell(0.0, 0.0, 2.0 * T, 1.0), cell(2.0 * T, 0.0, T, 1.0)],
            Split::LargeSmall => vec![cell(0.0, 0.0, 1.0, 2.0 * T), cell(0.0, 2.0 * T, 1.0, T)],
            Split::Corner => {
                // A box of 4:5, as far from the side as from the bottom.
                let short = aspect.min(1.0);
                let (w, h, away) = (0.38 * short / aspect, 0.38 * short * 1.25, 0.04 * short);
                vec![cell(0.0, 0.0, 1.0, 1.0), cell(1.0 - w - away / aspect, 1.0 - h - away, w, h)]
            }
            Split::ThreeRows => (0..3).map(|i| cell(0.0, i as f32 * T, 1.0, T)).collect(),
            Split::ThreeColumns => (0..3).map(|i| cell(i as f32 * T, 0.0, T, 1.0)).collect(),
            Split::OneOverTwo => vec![cell(0.0, 0.0, 1.0, 0.5), cell(0.0, 0.5, 0.5, 0.5), cell(0.5, 0.5, 0.5, 0.5)],
            Split::OneBesideTwo => vec![cell(0.0, 0.0, 0.5, 1.0), cell(0.5, 0.0, 0.5, 0.5), cell(0.5, 0.5, 0.5, 0.5)],
            Split::Four => vec![cell(0.0, 0.0, 0.5, 0.5), cell(0.5, 0.0, 0.5, 0.5), cell(0.0, 0.5, 0.5, 0.5), cell(0.5, 0.5, 0.5, 0.5)],
        }
    }
}

/// A place in a frame `aspect` wide and 1 high: its middle and its size.
type Spot = (f32, f32, f32, f32);

impl Cell {
    /// Without the gap, which is only between pictures and not around them.
    fn spot(self, aspect: f32, gap: f32) -> Spot {
        let half = gap * aspect.min(1.0) / 2.0;
        let edge = |at: f32, size: f32, sign: f32| if (0.001..0.999).contains(&at) { at * size + half * sign } else { at * size };
        let (l, r) = (edge(self.x, aspect, 1.0), edge(self.x + self.w, aspect, -1.0));
        let (t, b) = (edge(self.y, 1.0, 1.0), edge(self.y + self.h, 1.0, -1.0));
        ((l + r) / 2.0, (t + b) / 2.0, r - l, b - t)
    }
}

/// How many quarters a clip is turned.
fn quarters(c: &Clip) -> i32 {
    (c.xform.rotation / 90.0).round() as i32
}

/// Frame heights per source pixel at size 1.
fn unit(c: &Clip, aspect: f32) -> f32 {
    let (sw, sh) = c.shown_size();
    (aspect / sw).min(1.0 / sh)
}

fn spot_of(c: &Clip, aspect: f32) -> Spot {
    let ((sw, sh), k) = (c.shown_size(), unit(c, aspect) * c.xform.scale);
    let (w, h) = if quarters(c) % 2 == 0 { (sw * k, sh * k) } else { (sh * k, sw * k) };
    ((0.5 + c.xform.x) * aspect, 0.5 + c.xform.y, w, h)
}

/// The crop in another shape, around the same middle and as close.
fn reshaped(crop: Crop, c: &Clip, shape: f32) -> Crop {
    let close = crop.w.max(crop.h);
    let most = crop.shaped(c.src_width, c.src_height, shape);
    let (w, h) = (most.w * close, most.h * close);
    Crop { x: crop.x + (crop.w - w) / 2.0, y: crop.y + (crop.h - h) / 2.0, w, h }.tidy()
}

impl Project {
    /// The pictures seen at time `t`, from the bottom up.
    pub fn pictures_at(&self, t: f64) -> Vec<u64> {
        let main = self.clip_at(t).map(|i| self.clips[i].id);
        let over = self.overlay_order().into_iter().map(|i| &self.overlays[i]).filter(|o| t >= o.start && t < o.end()).map(|o| o.clip.id);
        main.into_iter().chain(over).collect()
    }

    /// Shows each of the clips in its cell, cropped to its shape around what
    /// it showed the middle of, and as close as it was.
    pub fn split(&mut self, ids: &[u64], split: Split, gap: f32) {
        let aspect = self.settings.aspect();
        // One in the corner has nothing beside it.
        let gap = if split == Split::Corner { 0.0 } else { gap };
        for (id, cell) in ids.iter().zip(split.cells(aspect)) {
            let (cx, cy, w, h) = cell.spot(aspect, gap);
            let Some(c) = self.any_clip_mut(*id) else { continue };
            let turns = quarters(c);
            let across = turns % 2 != 0;
            let shape = if across { h / w } else { w / h };
            c.crop = Some(reshaped(c.crop.map_or(Crop::FULL, Crop::tidy), c, shape)).filter(|k| !k.is_full());
            c.fit = Fit::Fit;
            let scale = if across { h } else { w } / (c.shown_size().0 * unit(c, aspect));
            c.xform = Transform { x: cx / aspect - 0.5, y: cy - 0.5, scale, rotation: (turns * 90) as f32, mirror: c.xform.mirror };
            // These would take it out of its place again.
            c.keys = Keys::default();
            c.motion = Motion::default();
        }
    }

    /// Moves the picture inside its place, by parts of what is shown of it,
    /// and brings it closer.
    pub fn move_inside(&mut self, id: u64, by: (f32, f32), closer: f32) {
        let Some(c) = self.any_clip_mut(id) else { return };
        let k = c.crop.map_or(Crop::FULL, Crop::tidy);
        let most = k.w.max(k.h);
        let size = (most / closer).clamp(most.min(0.25), 1.0) / most;
        let (w, h) = (k.w * size, k.h * size);
        let right = if c.xform.mirror { -by.0 } else { by.0 };
        c.crop = Some(Crop { x: k.x + (k.w - w) / 2.0 - right * w, y: k.y + (k.h - h) / 2.0 - by.1 * h, w, h }.tidy()).filter(|k| !k.is_full());
    }

    /// How the clips share the frame, if they do as [`Project::split`] puts
    /// them: the way, the cell of each and the gap. With places still empty
    /// it can be more than one way; `likely` is tried first.
    pub fn split_of(&self, ids: &[u64], likely: Option<Split>) -> Option<(Split, Vec<usize>, f32)> {
        let aspect = self.settings.aspect();
        let now: Vec<Spot> = ids.iter().map(|id| self.any_clip(*id).filter(|c| c.fit == Fit::Fit).map(|c| spot_of(c, aspect))).collect::<Option<_>>()?;
        likely.into_iter().chain(Split::ALL).filter(|s| s.cells(aspect).len() >= ids.len().max(2)).find_map(|split| {
            let cells = split.cells(aspect);
            let mut gap = 0.0f32;
            let mut order = Vec::new();
            for at in &now {
                let near = |a: f32, b: f32, by: f32| (a - b).abs() < by * aspect.min(1.0);
                let i = (0..cells.len()).filter(|i| !order.contains(i)).find(|i| {
                    let to = cells[*i].spot(aspect, 0.0);
                    near(at.0, to.0, 0.02) && near(at.1, to.1, 0.02) && near(at.2, to.2, 0.06) && near(at.3, to.3, 0.06)
                })?;
                let (to, c) = (cells[i].spot(aspect, 0.0), cells[i]);
                let sides = [c.x, c.x + c.w].iter().filter(|x| (0.001..0.999).contains(*x)).count();
                if sides > 0 && split != Split::Corner {
                    gap = gap.max((to.2 - at.2) * 2.0 / sides as f32 / aspect.min(1.0));
                } else if split != Split::Corner {
                    let sides = [c.y, c.y + c.h].iter().filter(|y| (0.001..0.999).contains(*y)).count().max(1);
                    gap = gap.max((to.3 - at.3) * 2.0 / sides as f32 / aspect.min(1.0));
                }
                order.push(i);
            }
            // One picture alone in the middle is just a picture.
            if order[..] != [0] && order.len() == 1 {
                return None;
            }
            Some((split, order, gap.clamp(0.0, Split::MAX_GAP)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::clip_quad;
    use crate::{ClipKind, MediaInfo, Orientation, Resolution, Settings};
    use std::path::PathBuf;

    #[test]
    fn pictures_share_the_frame() {
        for orientation in [Orientation::Portrait, Orientation::Landscape] {
            for split in Split::ALL {
                let mut p = Project::new("p", Settings::new(Resolution::K1, orientation));
                let info = |width, height| MediaInfo { duration: 5.0, width, height, has_video: true, has_audio: false };
                p.add_clip(PathBuf::from("0.mp4"), ClipKind::Video, &info(1920, 1080), None);
                let aspect = p.settings.aspect();
                let cells = split.cells(aspect);
                for (i, size) in [(1080, 1920), (1000, 1000), (3000, 700)].into_iter().enumerate().take(cells.len() - 1) {
                    p.add_overlay(PathBuf::from(format!("{i}.mp4")), ClipKind::Video, &info(size.0, size.1), 0.0);
                }
                // One of them lies on its side.
                p.overlays[0].clip.xform.rotation = 88.0;
                let ids = p.pictures_at(1.0);
                assert_eq!(ids.len(), cells.len(), "{split:?}");
                for gap in [0.0, 0.03] {
                    p.split(&ids, split, gap);
                    let (w, h) = (1000.0 * aspect, 1000.0);
                    for (id, cell) in ids.iter().zip(&cells) {
                        let q = clip_quad(p.any_clip(*id).unwrap(), w, h);
                        let (xs, ys) = (q.map(|c| c[0]), q.map(|c| c[1]));
                        let (l, r) = (xs.iter().copied().fold(f32::MAX, f32::min), xs.iter().copied().fold(f32::MIN, f32::max));
                        let (t, b) = (ys.iter().copied().fold(f32::MAX, f32::min), ys.iter().copied().fold(f32::MIN, f32::max));
                        let room = 2.0 + gap * 1000.0;
                        let want = [cell.x * w, (cell.x + cell.w) * w, cell.y * h, (cell.y + cell.h) * h];
                        for (a, b) in [l, r, t, b].into_iter().zip(want) {
                            assert!((a - b).abs() < room, "{orientation:?} {split:?} {gap}: {a} for {b}");
                        }
                    }
                    let (found, order, was) = p.split_of(&ids, None).unwrap();
                    assert_eq!((found, order), (split, (0..cells.len()).collect::<Vec<_>>()));
                    assert!((was - if split == Split::Corner { 0.0 } else { gap }).abs() < 0.004, "{split:?}: a gap of {was} for {gap}");
                }
                // The part that shows is moved and brought closer, and stays
                // like that in another place.
                p.split(&ids, split, 0.0);
                p.move_inside(ids[0], (0.1, 0.1), 2.0);
                p.split(&ids, split, 0.0);
                let k = p.any_clip(ids[0]).unwrap().crop.unwrap();
                assert!((k.w.max(k.h) - 0.5).abs() < 1e-3 && (k.x + k.w / 2.0 - 0.5).abs() > 0.004 && (k.y + k.h / 2.0 - 0.5).abs() > 0.004, "{split:?} {k:?}");
                assert_eq!(p.split_of(&ids, Some(split)).unwrap().0, split);
                p.move_inside(ids[0], (0.0, 0.0), 0.1);
                assert_eq!(p.any_clip(ids[0]).unwrap().crop.map_or(1.0, |k| k.w.max(k.h)), 1.0);
                // The other way round.
                let mut back = ids.clone();
                back.reverse();
                p.split(&back, split, 0.0);
                assert_eq!(p.split_of(&ids, None).unwrap().1, (0..cells.len()).rev().collect::<Vec<_>>(), "{split:?}");
            }
        }
    }
}
