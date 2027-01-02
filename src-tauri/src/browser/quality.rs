//! Frame selection for a stream. A wheel must only be sent once.
use chord_core::browser_stream::{End, Picture, Wheel};

#[derive(Default)]
pub struct Height {
    tall: bool,
    oversized: bool,
}

impl Height {
    pub fn capture(
        &mut self,
        input: Wheel,
        mut take: impl FnMut(Wheel, bool) -> Result<Picture, End>,
    ) -> Result<Picture, End> {
        // Only the first capture applies input. A failed expansion must
        // return to normal height even if the layout would allow a crop.
        if !self.tall {
            let mut picture = take(input, false)?;
            if self.oversized || !picture.tall {
                picture.tall = false;
                return Ok(picture);
            }
        }
        let wheel = if self.tall { input } else { Wheel::default() };
        match take(wheel, true) {
            Ok(picture) if picture.tall => {
                self.tall = true;
                return Ok(picture);
            }
            Err(End::TooLarge) => self.oversized = true,
            Err(error) => return Err(error),
            Ok(_) => {}
        }
        self.tall = false;
        let mut picture = take(Wheel::default(), false)?;
        picture.tall = false;
        Ok(picture)
    }
}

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
    fn oversized_tall_frame_retries_at_normal_height_without_replaying_input() {
        for already_tall in [false, true] {
            let mut height = Height {
                tall: already_tall,
                ..Default::default()
            };
            let mut attempts = Vec::new();
            let picture = height
                .capture(
                    Wheel {
                        dy: 100,
                        ..Default::default()
                    },
                    |wheel, tall| {
                        attempts.push((wheel.dy, tall));
                        if tall {
                            return Err(End::TooLarge);
                        }
                        Ok(Picture {
                            tall: true,
                            details: Default::default(),
                            jpeg: vec![],
                            top: 100,
                            address: String::new(),
                            bottom: false,
                        })
                    },
                )
                .ok()
                .unwrap();
            assert!(!picture.tall);
            assert_eq!(attempts.pop(), Some((0, false)));
            assert_eq!(
                attempts.pop(),
                Some((if already_tall { 100 } else { 0 }, true))
            );
            assert!(matches!(
                height.capture(Wheel::default(), |_, _| Err(End::TooLarge)),
                Err(End::TooLarge)
            ));
        }
    }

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
