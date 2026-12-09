//! A tracker of what a terminal's input stream has done to it.
//!
//! The tracker reads bytes one at a time the way a terminal's parser does,
//! as far as is needed to know two things: whether the stream is between
//! sequences, and which modes it has set that a freshly reset terminal would
//! not have. The first says where a stream can be cut and resumed; the
//! second, with [`Vt::restore`], says what to send a terminal that resumes
//! from such a cut so that it is in the modes the stream left it in.
//!
//! The modes kept are the alternate screen, mouse tracking and its
//! encoding, bracketed paste, focus reports, application cursor keys and
//! keypad, the cursor's visibility and autowrap. The scroll region
//! (DECSTBM), origin mode and the character sets chosen for G0 and G1 are
//! not: a cut inside a program that set them, line drawing selected for
//! one, shows plain letters for its lines until the program draws again.

/// The most parameters kept of one control sequence.
const MAX_PARAMS: usize = 32;

/// The DEC private modes that turn on mouse tracking.
const MOUSE_TRACKING: [u32; 4] = [9, 1000, 1002, 1003];

/// The DEC private modes that choose how the mouse is reported.
const MOUSE_ENCODING: [u32; 3] = [1005, 1006, 1015];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    /// An operating system command, ended by BEL or ST.
    Osc,
    /// A device control string, ended by ST.
    Dcs,
    /// A start of string, privacy message or application program command,
    /// ended by ST.
    Text,
}

/// The modes a stream has set, each as a terminal fresh from a reset would
/// not have it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Modes {
    /// The mode that switched to the alternate screen, if it is on.
    alternate: Option<u32>,
    /// Mouse tracking, encoding, bracketed paste and focus events, by mode
    /// number.
    set: Vec<u32>,
    application_cursor: bool,
    application_keypad: bool,
    cursor_hidden: bool,
    autowrap_off: bool,
}

impl Modes {
    fn private(&mut self, mode: u32, on: bool) {
        match mode {
            47 | 1047 | 1049 => self.alternate = on.then_some(mode),
            9 | 1000 | 1002 | 1003 | 1005 | 1006 | 1015 | 1004 | 2004 => {
                self.set.retain(|set| *set != mode);
                if on {
                    self.set.push(mode);
                }
            }
            1 => self.application_cursor = on,
            25 => self.cursor_hidden = !on,
            7 => self.autowrap_off = !on,
            _ => {}
        }
    }

    /// What DECSTR puts back: it leaves the screen, mouse, paste and focus
    /// modes as they are.
    fn soft_reset(&mut self) {
        self.application_cursor = false;
        self.application_keypad = false;
        self.cursor_hidden = false;
        self.autowrap_off = false;
    }
}

/// Where a terminal input stream has got to, byte by byte.
#[derive(Debug, Clone, Default)]
pub struct Vt {
    state: State,
    /// The continuation bytes still owed to a UTF-8 character begun.
    owed: u8,
    modes: Modes,
    /// The control sequence being read.
    private: bool,
    other_marker: bool,
    intermediate: Option<u8>,
    params: Vec<u32>,
    current: Option<u32>,
    separated: bool,
}

impl Vt {
    /// Reads the next byte of the stream.
    pub fn feed(&mut self, byte: u8) {
        match byte {
            0x1B => {
                self.begin();
                self.state = State::Escape;
                self.owed = 0;
                return;
            }
            0x18 | 0x1A => {
                self.state = State::Ground;
                self.owed = 0;
                return;
            }
            _ => {}
        }
        match self.state {
            State::Ground => self.ground(byte),
            State::Escape => self.escape(byte),
            State::EscapeIntermediate => match byte {
                0x30..=0x7E => self.state = State::Ground,
                0x80..=0xFF => self.ground(byte),
                _ => {}
            },
            State::CsiEntry | State::CsiParam => self.csi_param(byte),
            State::CsiIntermediate => match byte {
                0x20..=0x2F => self.intermediate = Some(byte),
                0x30..=0x3F => self.state = State::CsiIgnore,
                0x40..=0x7E => self.dispatch(byte),
                0x80..=0xFF => self.ground(byte),
                _ => {}
            },
            State::CsiIgnore => match byte {
                0x40..=0x7E => self.state = State::Ground,
                0x80..=0xFF => self.ground(byte),
                _ => {}
            },
            State::Osc => {
                if byte == 0x07 {
                    self.state = State::Ground;
                }
            }
            State::Dcs | State::Text => {}
        }
    }

    fn ground(&mut self, byte: u8) {
        self.state = State::Ground;
        if (0x80..=0xBF).contains(&byte) {
            self.owed = self.owed.saturating_sub(1);
            return;
        }
        self.owed = match byte {
            0xC0..=0xDF => 1,
            0xE0..=0xEF => 2,
            0xF0..=0xF7 => 3,
            _ => 0,
        };
    }

    fn escape(&mut self, byte: u8) {
        self.state = State::Ground;
        match byte {
            0x20..=0x2F => self.state = State::EscapeIntermediate,
            b'[' => {
                self.begin();
                self.state = State::CsiEntry;
            }
            b']' => self.state = State::Osc,
            b'P' => self.state = State::Dcs,
            b'X' | b'^' | b'_' => self.state = State::Text,
            b'c' => self.modes = Modes::default(),
            b'=' => self.modes.application_keypad = true,
            b'>' => self.modes.application_keypad = false,
            0x80..=0xFF => self.ground(byte),
            0x00..=0x1F | 0x7F => self.state = State::Escape,
            _ => {}
        }
    }

    fn csi_param(&mut self, byte: u8) {
        match byte {
            b'0'..=b'9' => {
                if self.state == State::CsiEntry {
                    self.state = State::CsiParam;
                }
                let digit = u32::from(byte - b'0');
                let value = self.current.unwrap_or(0);
                self.current = Some(value.saturating_mul(10).saturating_add(digit));
            }
            b':' | b';' => {
                self.state = State::CsiParam;
                self.separated = true;
                self.push_param();
            }
            b'<'..=b'?' => {
                if self.state == State::CsiEntry {
                    self.state = State::CsiParam;
                    if byte == b'?' {
                        self.private = true;
                    } else {
                        self.other_marker = true;
                    }
                } else {
                    self.state = State::CsiIgnore;
                }
            }
            0x20..=0x2F => {
                self.state = State::CsiIntermediate;
                self.intermediate = Some(byte);
            }
            0x40..=0x7E => self.dispatch(byte),
            0x80..=0xFF => self.ground(byte),
            _ => {}
        }
    }

    fn push_param(&mut self) {
        let value = self.current.take().unwrap_or(0);
        if self.params.len() < MAX_PARAMS {
            self.params.push(value);
        }
    }

    fn begin(&mut self) {
        self.private = false;
        self.other_marker = false;
        self.intermediate = None;
        self.params.clear();
        self.current = None;
        self.separated = false;
    }

    fn dispatch(&mut self, final_byte: u8) {
        self.state = State::Ground;
        if self.current.is_some() || self.separated {
            self.push_param();
        }
        if self.other_marker {
            return;
        }
        match (self.private, self.intermediate, final_byte) {
            (true, None, b'h' | b'l') => {
                for mode in std::mem::take(&mut self.params) {
                    self.modes.private(mode, final_byte == b'h');
                }
            }
            (false, Some(b'!'), b'p') => self.modes.soft_reset(),
            _ => {}
        }
    }

    /// Whether the stream is between sequences and between characters, so
    /// that the next byte begins one.
    pub fn is_clean(&self) -> bool {
        self.state == State::Ground && self.owed == 0
    }

    /// Treats the stream as between sequences and characters, keeping the
    /// modes it set.
    pub fn force_clean(&mut self) {
        self.state = State::Ground;
        self.owed = 0;
    }

    /// The sequences that put a terminal fresh from a reset into the modes
    /// the stream has set: the alternate screen, mouse tracking and
    /// encoding, bracketed paste, focus events, application cursor keys and
    /// keypad, a hidden cursor and autowrap off. Empty where all are at
    /// their defaults.
    pub fn restore(&self) -> String {
        let modes = &self.modes;
        let mut out = String::new();
        let mut on = |mode: u32| out.push_str(&format!("\x1b[?{mode}h"));
        if let Some(mode) = modes.alternate {
            on(mode);
        }
        for group in [&MOUSE_TRACKING[..], &MOUSE_ENCODING[..], &[2004, 1004]] {
            for mode in group {
                if modes.set.contains(mode) {
                    on(*mode);
                }
            }
        }
        if modes.application_cursor {
            on(1);
        }
        if modes.application_keypad {
            out.push_str("\x1b=");
        }
        if modes.cursor_hidden {
            out.push_str("\x1b[?25l");
        }
        if modes.autowrap_off {
            out.push_str("\x1b[?7l");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fed(bytes: &[u8]) -> Vt {
        let mut vt = Vt::default();
        for byte in bytes {
            vt.feed(*byte);
        }
        vt
    }

    #[test]
    fn a_fresh_stream_is_clean_with_nothing_to_restore() {
        let vt = Vt::default();
        assert!(vt.is_clean());
        assert_eq!(vt.restore(), "");
    }

    #[test]
    fn sequences_and_characters_are_unclean_until_they_end() {
        for open in [
            &b"\x1b"[..],
            b"\x1b[38;5;2",
            b"\x1b[?10",
            b"\x1b]8;;http://x",
            b"\x1b]0;title\x1b",
            b"\x1bPq#0",
            b"\x1b_data",
            b"\x1b(",
            "\u{20ac}".as_bytes().split_at(1).0,
        ] {
            assert!(!fed(open).is_clean(), "{open:?}");
        }
        for done in [
            &b"\x1b[38;5;208m"[..],
            b"\x1b]8;;http://x\x07",
            b"\x1b]8;;http://x\x1b\\",
            b"\x1bPq#0\x1b\\",
            b"\x1b_data\x1b\\",
            b"\x1b(B",
            b"\x1bM",
            "\u{20ac}".as_bytes(),
        ] {
            assert!(fed(done).is_clean(), "{done:?}");
        }
    }

    #[test]
    fn every_parameter_of_a_sequence_counts() {
        let vt = fed(b"\x1b[?1049;2004;1000;1006h");
        assert_eq!(vt.restore(), "\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[?2004h");
        let vt = fed(b"\x1b[?1049;2004;1000;1006h\x1b[?2004;1000l");
        assert_eq!(vt.restore(), "\x1b[?1049h\x1b[?1006h");
    }

    #[test]
    fn the_alternate_screen_is_restored_by_the_mode_that_set_it() {
        assert_eq!(fed(b"\x1b[?47h").restore(), "\x1b[?47h");
        assert_eq!(fed(b"\x1b[?1047h").restore(), "\x1b[?1047h");
        assert_eq!(fed(b"\x1b[?1049h").restore(), "\x1b[?1049h");
        assert_eq!(fed(b"\x1b[?1049h\x1b[?1049l").restore(), "");
    }

    #[test]
    fn cursor_keys_keypad_cursor_and_autowrap_are_restored() {
        let vt = fed(b"\x1b[?1h\x1b=\x1b[?25l\x1b[?7l\x1b[?1004h");
        assert_eq!(vt.restore(), "\x1b[?1004h\x1b[?1h\x1b=\x1b[?25l\x1b[?7l");
        let vt = fed(b"\x1b[?1h\x1b=\x1b[?25l\x1b[?7l\x1b[?25h\x1b[?7h\x1b>\x1b[?1l");
        assert_eq!(vt.restore(), "");
    }

    #[test]
    fn a_soft_reset_leaves_the_screen_and_mouse() {
        let vt = fed(b"\x1b[?1049h\x1b[?1000h\x1b[?1h\x1b=\x1b[?25l\x1b[?7l\x1b[!p");
        assert_eq!(vt.restore(), "\x1b[?1049h\x1b[?1000h");
    }

    #[test]
    fn a_full_reset_clears_every_mode() {
        let vt = fed(b"\x1b[?1049h\x1b[?1000h\x1b[?1h\x1b=\x1b[?25l\x1bc");
        assert!(vt.is_clean());
        assert_eq!(vt.restore(), "");
    }

    #[test]
    fn sequences_that_are_not_modes_change_nothing() {
        let vt = fed(b"\x1b[1049h\x1b[?1049s\x1b[?1049r\x1b[>1049h\x1b]0;title\x07");
        assert_eq!(vt.restore(), "");
        let vt = fed(b"\x1bPq?2004h\x1b\\\x1b]0;?2004h\x07");
        assert_eq!(vt.restore(), "");
    }

    #[test]
    fn forcing_clean_keeps_the_modes() {
        let mut vt = fed(b"\x1b[?2004h\x1b]0;endless");
        assert!(!vt.is_clean());
        vt.force_clean();
        assert!(vt.is_clean());
        assert_eq!(vt.restore(), "\x1b[?2004h");
    }
}
