//! Terminal-size breakpoints that pick which screen layout to draw.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Compact,
    Mid,
    Full,
}

// Picks the layout mode from the terminal width in columns.
pub fn mode_for(width: u16) -> Mode {
    match width {
        0..70 => Mode::Compact,
        70..120 => Mode::Mid,
        _ => Mode::Full,
    }
}

// True when the terminal is too small to draw anything useful.
pub fn too_small(width: u16, height: u16) -> bool {
    width < 40 || height < 12
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_breakpoints() {
        assert_eq!(mode_for(69), Mode::Compact);
        assert_eq!(mode_for(70), Mode::Mid);
        assert_eq!(mode_for(119), Mode::Mid);
        assert_eq!(mode_for(120), Mode::Full);
    }

    #[test]
    fn too_small_guard() {
        assert!(too_small(39, 30));
        assert!(too_small(100, 11));
        assert!(!too_small(40, 12));
    }
}
