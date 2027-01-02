//! A tab has one native viewport, even when several phones watch it.
use super::capture::Frame;
use crate::browser_stream::Viewport;

#[derive(Default)]
pub struct Parking {
    viewers: Vec<(u64, Viewport)>,
    original: Option<Frame>,
}

#[derive(Debug, PartialEq)]
pub struct Placement {
    pub leader: bool,
    pub size: Viewport,
    pub park: bool,
    pub first: bool,
}

impl Parking {
    pub fn join(&mut self, key: u64, size: Viewport) {
        self.viewers.push((key, size));
    }
    pub fn plan(&mut self, key: u64, shown: bool, frame: Frame) -> Option<Placement> {
        if !self.viewers.iter().any(|v| v.0 == key) {
            return None;
        }
        let (owner, size) = self.viewers[0];
        let first = !shown && self.original.is_none();
        if first {
            self.original = Some(frame);
        }
        Some(Placement {
            leader: owner == key,
            size,
            park: !shown,
            first,
        })
    }
    pub fn show(&mut self) -> Option<Frame> {
        self.original.take()
    }
    pub fn leave(&mut self, key: u64) -> Option<Frame> {
        self.viewers.retain(|v| v.0 != key);
        if self.empty() {
            self.show()
        } else {
            None
        }
    }
    pub fn empty(&self) -> bool {
        self.viewers.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FRAME: Frame = Frame {
        x: 4.,
        y: 8.,
        width: 900.,
        height: 500.,
    };
    const PHONE: Viewport = Viewport {
        width: 390,
        height: 700,
        direct: false,
    };
    #[test]
    fn first_viewer_controls_size_until_it_leaves() {
        let mut p = Parking::default();
        p.join(1, PHONE);
        p.join(
            2,
            Viewport {
                width: 450,
                ..PHONE
            },
        );
        assert!(p.plan(1, false, FRAME).unwrap().first);
        let other = p
            .plan(
                2,
                false,
                Frame {
                    width: 390.,
                    ..FRAME
                },
            )
            .unwrap();
        assert!(!other.leader && !other.first);
        assert_eq!(other.size, PHONE);
        assert_eq!(p.leave(1), None);
        assert_eq!(p.plan(2, false, FRAME).unwrap().size.width, 450);
        assert_eq!(p.leave(2), Some(FRAME));
        assert_eq!(p.plan(2, false, FRAME), None);
    }
    #[test]
    fn showing_takes_back_the_view_and_cleanup_cannot_move_it() {
        let mut p = Parking::default();
        p.join(1, PHONE);
        assert!(!p.plan(1, true, FRAME).unwrap().park);
        assert!(p.plan(1, false, FRAME).unwrap().park);
        assert_eq!(p.show(), Some(FRAME));
        assert_eq!(p.leave(1), None);
    }
}
