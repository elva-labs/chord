//! A tab has one native viewport, even when several phones watch it.
use super::capture::Frame;
use crate::browser_stream::Viewport;

#[derive(Default)]
pub struct Parking {
    viewers: Vec<(u64, Viewport, String)>,
    idle: Option<u64>,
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
    pub fn join(&mut self, key: u64, size: Viewport, device: &str) {
        self.idle = None;
        // A replacement connection inherits this device's place in line.
        if let Some(viewer) = self.viewers.iter_mut().find(|v| v.2 == device) {
            viewer.0 = key;
            viewer.1 = size;
        } else {
            self.viewers.push((key, size, device.to_owned()));
        }
    }
    pub fn plan(&mut self, key: u64, shown: bool, frame: Frame) -> Option<Placement> {
        if !self.viewers.iter().any(|v| v.0 == key) {
            return None;
        }
        let (owner, size, _) = self.viewers[0];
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
    pub fn take_idle(&mut self) -> Option<Frame> {
        self.idle?;
        self.show()
    }
    pub fn leave(&mut self, key: u64) -> bool {
        let Some(index) = self.viewers.iter().position(|v| v.0 == key) else {
            return false;
        };
        self.viewers.remove(index);
        if self.viewers.is_empty() {
            self.idle = Some(key);
            true
        } else {
            false
        }
    }
    pub fn expired(&self, key: u64) -> bool {
        self.idle == Some(key)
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
    fn agent_reclaims_only_an_idle_view_and_only_once() {
        let mut p = Parking::default();
        p.join(1, PHONE, "a");
        p.plan(1, false, FRAME);
        assert_eq!(p.take_idle(), None);
        assert!(p.leave(1));
        assert_eq!(p.take_idle(), Some(FRAME));
        assert_eq!(p.show(), None);
        p.join(2, PHONE, "a");
        assert!(p.plan(2, false, FRAME).unwrap().first);
    }
    #[test]
    fn reconnect_keeps_the_parked_position() {
        let mut p = Parking::default();
        p.join(1, PHONE, "a");
        assert!(p.plan(1, false, FRAME).unwrap().first);
        assert!(p.leave(1));
        assert!(p.expired(1));
        p.join(2, PHONE, "a");
        assert!(!p.expired(1));
        assert!(!p.plan(2, false, FRAME).unwrap().first);
    }
    #[test]
    fn reconnect_replaces_the_old_worker_without_losing_control() {
        let mut p = Parking::default();
        p.join(1, PHONE, "a");
        p.join(2, PHONE, "b");
        p.join(3, PHONE, "a");
        assert!(!p.leave(1));
        assert!(p.plan(3, false, FRAME).unwrap().leader);
        assert!(!p.plan(2, false, FRAME).unwrap().leader);
    }
    #[test]
    fn first_viewer_controls_size_until_it_leaves() {
        let mut p = Parking::default();
        p.join(1, PHONE, "a");
        p.join(
            2,
            Viewport {
                width: 450,
                ..PHONE
            },
            "b",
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
        assert!(!p.leave(1));
        assert_eq!(p.plan(2, false, FRAME).unwrap().size.width, 450);
        assert!(p.leave(2));
        assert!(p.expired(2));
        assert_eq!(p.show(), Some(FRAME));
        assert_eq!(p.plan(2, false, FRAME), None);
    }
    #[test]
    fn showing_takes_back_the_view_and_cleanup_cannot_move_it() {
        let mut p = Parking::default();
        p.join(1, PHONE, "a");
        assert!(!p.plan(1, true, FRAME).unwrap().park);
        assert!(p.plan(1, false, FRAME).unwrap().park);
        assert_eq!(p.show(), Some(FRAME));
        assert!(p.leave(1));
        assert_eq!(p.show(), None);
    }
}
