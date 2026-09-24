use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum Command {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    LeftThird,
    MiddleThird,
    RightThird,
    LeftTwoThirds,
    RightTwoThirds,
    Center,
    Maximize,
    FillWidth,
    FillHeight,
    PreviousMonitor,
    NextMonitor,
    Undo,
}
impl Command {
    pub const ALL: [Self; 20] = [
        Self::Left,
        Self::Right,
        Self::Top,
        Self::Bottom,
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
        Self::LeftThird,
        Self::MiddleThird,
        Self::RightThird,
        Self::LeftTwoThirds,
        Self::RightTwoThirds,
        Self::Center,
        Self::Maximize,
        Self::FillWidth,
        Self::FillHeight,
        Self::PreviousMonitor,
        Self::NextMonitor,
        Self::Undo,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left half",
            Self::Right => "Right half",
            Self::Top => "Top half",
            Self::Bottom => "Bottom half",
            Self::TopLeft => "Top left quarter",
            Self::TopRight => "Top right quarter",
            Self::BottomLeft => "Bottom left quarter",
            Self::BottomRight => "Bottom right quarter",
            Self::LeftThird => "Left third",
            Self::MiddleThird => "Middle third",
            Self::RightThird => "Right third",
            Self::LeftTwoThirds => "Left two-thirds",
            Self::RightTwoThirds => "Right two-thirds",
            Self::Center => "Center",
            Self::Maximize => "Maximize",
            Self::FillWidth => "Fill width",
            Self::FillHeight => "Fill height",
            Self::PreviousMonitor => "Previous monitor",
            Self::NextMonitor => "Next monitor",
            Self::Undo => "Undo",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn fit(self, area: Self) -> Self {
        let w = self.w.clamp(1, area.w.max(1));
        let h = self.h.clamp(1, area.h.max(1));
        Self::new(
            self.x.clamp(area.x, area.x + area.w - w),
            self.y.clamp(area.y, area.y + area.h - h),
            w,
            h,
        )
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Monitor {
    pub id: String,
    pub bounds: Rect,
    pub work: Rect,
}
pub(crate) fn order_monitors(monitors: &mut [Monitor]) {
    monitors.sort_by(|a, b| (a.bounds.x, a.bounds.y, &a.id).cmp(&(b.bounds.x, b.bounds.y, &b.id)));
}
pub(crate) fn adjacent_monitor(current: usize, count: usize, next: bool) -> usize {
    debug_assert!(count > 0 && current < count);
    (current + if next { 1 } else { count - 1 }) % count
}
pub(crate) fn placement(cmd: Command, area: Rect, current: Rect) -> Rect {
    use Command::*;
    let grid = |x1, x2, xd, y1, y2, yd| {
        let l = area.w * x1 / xd;
        let r = area.w * x2 / xd;
        let t = area.h * y1 / yd;
        let b = area.h * y2 / yd;
        Rect::new(area.x + l, area.y + t, r - l, b - t)
    };
    match cmd {
        Left => grid(0, 1, 2, 0, 1, 1),
        Right => grid(1, 2, 2, 0, 1, 1),
        Top => grid(0, 1, 1, 0, 1, 2),
        Bottom => grid(0, 1, 1, 1, 2, 2),
        TopLeft => grid(0, 1, 2, 0, 1, 2),
        TopRight => grid(1, 2, 2, 0, 1, 2),
        BottomLeft => grid(0, 1, 2, 1, 2, 2),
        BottomRight => grid(1, 2, 2, 1, 2, 2),
        LeftThird => grid(0, 1, 3, 0, 1, 1),
        MiddleThird => grid(1, 2, 3, 0, 1, 1),
        RightThird => grid(2, 3, 3, 0, 1, 1),
        LeftTwoThirds => grid(0, 2, 3, 0, 1, 1),
        RightTwoThirds => grid(1, 3, 3, 0, 1, 1),
        Center => {
            let r = current.fit(area);
            Rect::new(
                area.x + (area.w - r.w) / 2,
                area.y + (area.h - r.h) / 2,
                r.w,
                r.h,
            )
        }
        FillWidth => Rect::new(area.x, current.y, area.w, current.h),
        FillHeight => Rect::new(current.x, area.y, current.w, area.h),
        Maximize => area,
        _ => current,
    }
}
pub(crate) fn transfer(rect: Rect, from: Rect, to: Rect) -> Rect {
    let scale = |v: i32, src: i32, dst: i32| -> i32 {
        (i64::from(v) * i64::from(dst) / i64::from(src.max(1))) as i32
    };
    Rect::new(
        to.x + scale(rect.x - from.x, from.w, to.w),
        to.y + scale(rect.y - from.y, from.h, to.h),
        scale(rect.w, from.w, to.w).max(1),
        scale(rect.h, from.h, to.h).max(1),
    )
    .fit(to)
}

pub(crate) struct UndoStore<T> {
    entries: std::collections::HashMap<usize, T>,
}
impl<T> Default for UndoStore<T> {
    fn default() -> Self {
        Self {
            entries: std::collections::HashMap::new(),
        }
    }
}
impl<T> UndoStore<T> {
    pub fn remember(&mut self, key: usize, value: T, changed: bool) {
        if changed {
            self.entries.insert(key, value);
        }
    }
    pub fn get(&self, key: usize) -> Option<&T> {
        self.entries.get(&key)
    }
    pub fn consume(&mut self, key: usize) {
        self.entries.remove(&key);
    }
    pub fn retain(&mut self, valid: impl FnMut(&usize, &mut T) -> bool) {
        self.entries.retain(valid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partitions_have_no_gaps() {
        for w in 3..200 {
            let a = Rect::new(-301, -51, w, 103);
            let c = Rect::default();
            let l = placement(Command::Left, a, c);
            let r = placement(Command::Right, a, c);
            assert_eq!(l.x + l.w, r.x);
            assert_eq!(l.w + r.w, w);
            let parts = [
                Command::LeftThird,
                Command::MiddleThird,
                Command::RightThird,
            ]
            .map(|cmd| placement(cmd, a, c));
            assert_eq!(parts.iter().map(|r| r.w).sum::<i32>(), w);
            assert_eq!(parts[0].x + parts[0].w, parts[1].x);
            assert_eq!(parts[1].x + parts[1].w, parts[2].x);
            let quarters = [
                Command::TopLeft,
                Command::TopRight,
                Command::BottomLeft,
                Command::BottomRight,
            ]
            .map(|cmd| placement(cmd, a, c));
            assert_eq!(quarters.iter().map(|r| r.w * r.h).sum::<i32>(), a.w * a.h);
            assert_eq!(quarters[0].y + quarters[0].h, quarters[2].y);
            assert_eq!(quarters[1].x + quarters[1].w, a.x + a.w);
        }
    }
    #[test]
    fn center_and_fit() {
        let a = Rect::new(-1000, 50, 1000, 800);
        assert_eq!(
            placement(Command::Center, a, Rect::new(4, 5, 400, 300)),
            Rect::new(-700, 300, 400, 300)
        );
        assert_eq!(placement(Command::Center, a, Rect::new(4, 5, 2000, 900)), a);
    }
    #[test]
    fn fill_preserves_other_axis() {
        let a = Rect::new(-500, 20, 1000, 800);
        let r = Rect::new(-700, -50, 400, 300);
        assert_eq!(
            placement(Command::FillWidth, a, r),
            Rect::new(-500, -50, 1000, 300)
        );
        assert_eq!(
            placement(Command::FillHeight, a, r),
            Rect::new(-700, 20, 400, 800)
        );
    }
    #[test]
    fn proportional_transfer() {
        assert_eq!(
            transfer(
                Rect::new(-900, 100, 400, 300),
                Rect::new(-1000, 0, 1000, 800),
                Rect::new(0, 40, 2000, 1600)
            ),
            Rect::new(200, 240, 800, 600)
        );
        let destination = Rect::new(-2000, -1200, 800, 600);
        assert_eq!(
            transfer(
                Rect::new(-500, -500, 3000, 2000),
                Rect::new(0, 0, 1000, 800),
                destination
            ),
            destination
        );
        assert_eq!(adjacent_monitor(0, 3, false), 2);
        assert_eq!(adjacent_monitor(2, 3, true), 0);
        assert_eq!(adjacent_monitor(0, 1, true), 0);
    }
    #[test]
    fn monitor_order_is_deterministic() {
        let mut m = vec![
            Monitor {
                id: "b".into(),
                bounds: Rect::new(0, 0, 1, 1),
                work: Rect::default(),
            },
            Monitor {
                id: "a".into(),
                bounds: Rect::new(0, 0, 1, 1),
                work: Rect::default(),
            },
            Monitor {
                id: "c".into(),
                bounds: Rect::new(-1, 10, 1, 1),
                work: Rect::default(),
            },
        ];
        order_monitors(&mut m);
        assert_eq!(
            m.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["c", "a", "b"]
        );
    }
    #[test]
    fn undo_replaces_only_success_and_consumes() {
        let mut s = UndoStore::<i32>::default();
        s.remember(1, 10, true);
        s.remember(1, 20, false);
        assert_eq!(s.get(1), Some(&10));
        s.remember(1, 30, true);
        assert_eq!(s.get(1), Some(&30));
        s.consume(1);
        assert_eq!(s.get(1), None);
    }
}
