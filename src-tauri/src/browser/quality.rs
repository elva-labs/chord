//! Width selection for one capture. A wheel must only be sent once.
use chord_core::browser_stream::{End, Wheel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    Sharp,
    Medium,
    Soft,
}

impl Detail {
    pub fn width(self, view: f64, phone: u16) -> f64 {
        let full = view.min(1100.);
        let soft = (f64::from(phone) * 0.6).min(full);
        match self {
            Self::Sharp => full,
            Self::Medium => (full + soft) / 2.,
            Self::Soft => soft,
        }
    }
    /// Keep the last width that fit until the next scroll.
    pub fn capture<T>(
        &mut self,
        mut input: Wheel,
        mut take: impl FnMut(Wheel, Self) -> Result<T, End>,
    ) -> Result<T, End> {
        loop {
            match take(input, *self) {
                Err(End::TooLarge) => {
                    *self = self.reduce().ok_or(End::TooLarge)?;
                    input = Wheel::default();
                }
                result => return result,
            }
        }
    }

    fn reduce(self) -> Option<Self> {
        match self {
            Self::Sharp => Some(Self::Medium),
            Self::Medium => Some(Self::Soft),
            Self::Soft => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_sharp_and_medium_frames_reach_the_working_scroll_width() {
        let mut detail = Detail::Sharp;
        let mut attempts = Vec::new();
        let scroll = Wheel {
            dy: 100,
            ..Default::default()
        };
        let result = detail.capture(scroll, |input, attempt| {
            let width = attempt.width(900., 390);
            attempts.push((input.dy, width));
            let bytes = 292. * 1024. * width / 900.;
            if bytes > 180. * 1024. {
                Err(End::TooLarge)
            } else {
                Ok(())
            }
        });
        assert!(result.is_ok());
        assert_eq!(attempts, vec![(100, 900.), (0, 567.), (0, 234.)]);
        assert_eq!(detail, Detail::Soft);
        assert!(matches!(
            detail.capture::<()>(scroll, |_, _| Err(End::TooLarge)),
            Err(End::TooLarge)
        ));
    }
}
