//! Where the tray flyout opens: next to the tray icon, on whichever edge of whichever monitor
//! the taskbar is. Pure, in physical pixels, so it is tested without a desktop.

/// A rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn right(self) -> i32 {
        self.x + self.width
    }

    fn bottom(self) -> i32 {
        self.y + self.height
    }

    fn center(self) -> (i32, i32) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }
}

/// The monitor edge the taskbar is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// Finds the taskbar's edge from the gap between the monitor and its work area. An
/// auto-hidden taskbar leaves no gap; then the edge nearest the tray icon wins.
pub fn taskbar_edge(monitor: Rect, work: Rect, icon: Option<Rect>) -> Edge {
    if work.y > monitor.y {
        return Edge::Top;
    }
    if work.bottom() < monitor.bottom() {
        return Edge::Bottom;
    }
    if work.x > monitor.x {
        return Edge::Left;
    }
    if work.right() < monitor.right() {
        return Edge::Right;
    }
    let Some(icon) = icon else {
        return Edge::Bottom;
    };
    let (cx, cy) = icon.center();
    let distances = [
        (cy - monitor.y, Edge::Top),
        (monitor.bottom() - cy, Edge::Bottom),
        (cx - monitor.x, Edge::Left),
        (monitor.right() - cx, Edge::Right),
    ];
    distances
        .into_iter()
        .min_by_key(|(distance, _)| *distance)
        .map_or(Edge::Bottom, |(_, edge)| edge)
}

/// Where a flyout of `size` (physical pixels) goes: `gap` pixels clear of the taskbar,
/// centred on the icon along the taskbar and kept inside the work area, shrunk if the work
/// area is smaller. Without an icon position (opened from the keyboard or a menu) it goes in
/// the corner by the clock.
pub fn flyout_rect(
    monitor: Rect,
    work: Rect,
    icon: Option<Rect>,
    size: (i32, i32),
    gap: i32,
) -> Rect {
    let width = size.0.min(work.width - 2 * gap).max(1);
    let height = size.1.min(work.height - 2 * gap).max(1);
    let clamp_x = |x: i32| x.clamp(work.x + gap, work.right() - width - gap);
    let clamp_y = |y: i32| y.clamp(work.y + gap, work.bottom() - height - gap);
    let (cx, cy) = icon.map_or((work.right(), work.bottom()), Rect::center);
    let (x, y) = match taskbar_edge(monitor, work, icon) {
        Edge::Bottom => (clamp_x(cx - width / 2), work.bottom() - height - gap),
        Edge::Top => (clamp_x(cx - width / 2), work.y + gap),
        Edge::Left => (work.x + gap, clamp_y(cy - height / 2)),
        Edge::Right => (work.right() - width - gap, clamp_y(cy - height / 2)),
    };
    Rect::new(x, y, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Rect = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    const SIZE: (i32, i32) = (360, 500);

    fn inside(work: Rect, r: Rect) -> bool {
        r.x >= work.x && r.y >= work.y && r.right() <= work.right() && r.bottom() <= work.bottom()
    }

    fn at(r: Rect) -> (i32, i32) {
        (r.x, r.y)
    }

    #[test]
    fn bottom_taskbar_opens_above_the_icon() {
        let work = Rect::new(0, 0, 1920, 1032);
        let icon = Rect::new(1700, 1040, 32, 32);
        assert_eq!(taskbar_edge(MONITOR, work, Some(icon)), Edge::Bottom);
        let r = flyout_rect(MONITOR, work, Some(icon), SIZE, 12);
        assert_eq!(at(r), (1536, 1032 - 500 - 12));
        assert!(inside(work, r));
    }

    #[test]
    fn top_taskbar_opens_below() {
        let work = Rect::new(0, 48, 1920, 1032);
        let icon = Rect::new(1800, 8, 32, 32);
        let r = flyout_rect(MONITOR, work, Some(icon), SIZE, 12);
        assert_eq!(r.y, 60);
        // Pushed left so it stays on screen.
        assert_eq!(r.x, 1920 - 360 - 12);
        assert!(inside(work, r));
    }

    #[test]
    fn left_and_right_taskbars_open_beside_it() {
        let work = Rect::new(62, 0, 1858, 1080);
        let icon = Rect::new(15, 900, 32, 32);
        assert_eq!(taskbar_edge(MONITOR, work, Some(icon)), Edge::Left);
        let r = flyout_rect(MONITOR, work, Some(icon), SIZE, 12);
        assert_eq!(r.x, 74);
        assert!(inside(work, r));

        let work = Rect::new(0, 0, 1858, 1080);
        let icon = Rect::new(1875, 40, 32, 32);
        assert_eq!(taskbar_edge(MONITOR, work, Some(icon)), Edge::Right);
        let r = flyout_rect(MONITOR, work, Some(icon), SIZE, 12);
        assert_eq!(at(r), (1858 - 360 - 12, 12));
        assert!(inside(work, r));
    }

    #[test]
    fn second_monitor_with_negative_coordinates() {
        let monitor = Rect::new(-2560, -200, 2560, 1440);
        let work = Rect::new(-2560, -200, 2560, 1380);
        let icon = Rect::new(-300, 1190, 40, 40);
        let r = flyout_rect(monitor, work, Some(icon), SIZE, 12);
        assert_eq!(at(r), (-300 + 20 - 180, 1180 - 500 - 12));
        assert!(inside(work, r));
    }

    #[test]
    fn auto_hidden_taskbar_uses_the_nearest_edge() {
        let icon = Rect::new(1880, 500, 32, 32);
        assert_eq!(taskbar_edge(MONITOR, MONITOR, Some(icon)), Edge::Right);
        assert_eq!(taskbar_edge(MONITOR, MONITOR, None), Edge::Bottom);
    }

    #[test]
    fn without_an_icon_it_sits_by_the_clock() {
        let work = Rect::new(0, 0, 1920, 1032);
        let r = flyout_rect(MONITOR, work, None, SIZE, 12);
        assert_eq!(at(r), (1920 - 360 - 12, 1032 - 500 - 12));
    }

    #[test]
    fn a_flyout_taller_than_the_work_area_is_cut_to_fit() {
        let work = Rect::new(0, 0, 800, 400);
        let monitor = Rect::new(0, 0, 800, 440);
        let r = flyout_rect(monitor, work, None, SIZE, 12);
        assert!(inside(work, r));
        assert_eq!(r.height, 400 - 24);
    }
}
