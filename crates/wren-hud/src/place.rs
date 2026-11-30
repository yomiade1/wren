//! Where the indicator goes: the work area of the focused window's monitor (finding R17),
//! in that monitor's physical pixels, at the position and size from settings.

use serde::Serialize;
use wren_store::settings::{IndicatorPosition, IndicatorSize};

/// Gap between a floating indicator and the edges of the work area, in CSS pixels.
pub const MARGIN: f64 = 16.0;

/// A rectangle in physical pixels (a monitor's work area).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// Position and size in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// How the page draws itself for a size and position setting.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Layout {
    /// Width in CSS pixels.
    pub width: f64,
    /// Lines of live caption shown before older words scroll away.
    pub caption_lines: u8,
    /// Attached to the top edge (square top corners) rather than floating.
    pub edge: bool,
}

pub fn layout(position: IndicatorPosition, size: IndicatorSize) -> Layout {
    let (width, caption_lines) = match size {
        IndicatorSize::Compact => (360.0, 1),
        IndicatorSize::Regular => (460.0, 2),
        IndicatorSize::Large => (620.0, 4),
    };
    Layout {
        width,
        caption_lines,
        edge: position == IndicatorPosition::TopEdge,
    }
}

/// Places a window of `width` × `height` CSS pixels in `work` at `scale` (1.0 = 96 DPI).
/// Always inside the work area, even when the area is smaller than the window.
pub fn place(
    work: Area,
    scale: f64,
    position: IndicatorPosition,
    width: f64,
    height: f64,
) -> Placement {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let px = |css: f64| (css * scale).round() as i32;
    let margin = px(MARGIN);
    let width = px(width).clamp(1, (work.width() - 2 * margin).max(1));
    let edge = position == IndicatorPosition::TopEdge;
    let height_room = if edge {
        work.height() - margin
    } else {
        work.height() - 2 * margin
    };
    let height = px(height).clamp(1, height_room.max(1));

    let left = work.left + margin;
    let centre = work.left + (work.width() - width) / 2;
    let right = work.right - margin - width;
    let top = work.top + margin;
    let bottom = work.bottom - margin - height;
    let (x, y) = match position {
        IndicatorPosition::TopEdge => (centre, work.top),
        IndicatorPosition::TopLeft => (left, top),
        IndicatorPosition::TopCenter => (centre, top),
        IndicatorPosition::TopRight => (right, top),
        IndicatorPosition::BottomLeft => (left, bottom),
        IndicatorPosition::BottomCenter => (centre, bottom),
        IndicatorPosition::BottomRight => (right, bottom),
    };
    Placement {
        x: x.max(work.left),
        y: y.max(work.top),
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_HD: Area = Area {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };

    fn inside(p: Placement, a: Area) -> bool {
        p.x >= a.left && p.y >= a.top && p.x + p.width <= a.right && p.y + p.height <= a.bottom
    }

    #[test]
    fn top_edge_is_centred_and_touches_the_top() {
        let p = place(FULL_HD, 1.0, IndicatorPosition::TopEdge, 460.0, 90.0);
        assert_eq!(
            p,
            Placement {
                x: 730,
                y: 0,
                width: 460,
                height: 90
            }
        );
    }

    #[test]
    fn corners_keep_the_margin() {
        let br = place(FULL_HD, 1.0, IndicatorPosition::BottomRight, 460.0, 90.0);
        assert_eq!((br.x, br.y), (1920 - 16 - 460, 1040 - 16 - 90));
        let tl = place(FULL_HD, 1.0, IndicatorPosition::TopLeft, 460.0, 90.0);
        assert_eq!((tl.x, tl.y), (16, 16));
        let bc = place(FULL_HD, 1.0, IndicatorPosition::BottomCenter, 460.0, 90.0);
        assert_eq!(bc.x, 730);
    }

    #[test]
    fn scales_to_the_monitor() {
        // A 4K monitor at 200% to the right of the first one, taskbar at the bottom.
        let area = Area {
            left: 1920,
            top: 0,
            right: 1920 + 3840,
            bottom: 2160 - 96,
        };
        let p = place(area, 2.0, IndicatorPosition::TopEdge, 460.0, 90.0);
        assert_eq!((p.width, p.height), (920, 180));
        assert_eq!(p.x, 1920 + (3840 - 920) / 2);
        assert!(inside(p, area));
    }

    #[test]
    fn monitors_left_of_and_above_the_primary_have_negative_coordinates() {
        let area = Area {
            left: -2560,
            top: -300,
            right: 0,
            bottom: 1140,
        };
        for position in [
            IndicatorPosition::TopEdge,
            IndicatorPosition::TopLeft,
            IndicatorPosition::BottomRight,
        ] {
            let p = place(area, 1.25, position, 620.0, 140.0);
            assert!(inside(p, area), "{position:?} {p:?}");
        }
    }

    #[test]
    fn never_larger_than_the_work_area() {
        let tiny = Area {
            left: 100,
            top: 100,
            right: 400,
            bottom: 250,
        };
        for position in [
            IndicatorPosition::TopEdge,
            IndicatorPosition::TopRight,
            IndicatorPosition::BottomLeft,
        ] {
            let p = place(tiny, 2.5, position, 620.0, 400.0);
            assert!(inside(p, tiny), "{position:?} {p:?}");
        }
    }

    #[test]
    fn a_bad_scale_falls_back_to_one() {
        let p = place(FULL_HD, f64::NAN, IndicatorPosition::TopLeft, 460.0, 90.0);
        assert_eq!(p.width, 460);
    }

    #[test]
    fn layout_follows_settings() {
        let l = layout(IndicatorPosition::BottomLeft, IndicatorSize::Large);
        assert_eq!((l.width, l.caption_lines, l.edge), (620.0, 4, false));
        assert!(layout(IndicatorPosition::TopEdge, IndicatorSize::Compact).edge);
    }
}
