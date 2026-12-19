//! Translates mouse events into the SGR mouse-reporting escape sequences a
//! PTY-connected program expects, when it has requested mouse reporting -
//! see `openspec/changes/terminal-rendering/specs/terminal-input/spec.md`.

/// Which mouse button (or wheel direction) an event concerns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    /// Pure pointer motion with no button held (`TermMode::MOUSE_MOTION`, 1003).
    None,
}

/// Modifier keys held during a mouse event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MouseModifiers {
    pub shift:   bool,
    pub alt:     bool,
    pub control: bool,
}

/// A mouse button press/release/motion at a grid cell, for translation into SGR
/// mouse-reporting bytes.
#[derive(Debug, Clone, Copy)]
pub struct MouseInput {
    /// 0-indexed grid row.
    pub row:       usize,
    /// 0-indexed grid column.
    pub column:    usize,
    pub button:    MouseButton,
    pub pressed:   bool,
    pub motion:    bool,
    pub modifiers: MouseModifiers,
}

/// Returns the SGR mouse-reporting bytes for `input`, or `None` if the
/// running program hasn't enabled SGR mouse mode (`sgr_mouse_mode`) - the
/// caller should fall back to normal scrollback/selection in that case.
pub fn mouse_to_bytes(input: MouseInput, sgr_mouse_mode: bool) -> Option<Vec<u8>> {
    if !sgr_mouse_mode {
        return None;
    }
    let mut code: u8 = match input.button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::None => 3,
        // Wheel events are reported as "presses" of these synthetic
        // buttons (64/65), never released, per xterm's SGR convention.
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
    };
    if input.motion {
        code |= 32;
    }
    if input.modifiers.shift {
        code |= 4;
    }
    if input.modifiers.alt {
        code |= 8;
    }
    if input.modifiers.control {
        code |= 16;
    }
    // SGR mouse reporting is 1-indexed.
    let column = input.column + 1;
    let row = input.row + 1;
    let action = if input.pressed || input.motion { 'M' } else { 'm' };
    Some(format!("\x1b[<{code};{column};{row}{action}").into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn basic_input(row: usize, column: usize, button: MouseButton, pressed: bool) -> MouseInput {
        MouseInput { row,
                     column,
                     button,
                     pressed,
                     motion: false,
                     modifiers: MouseModifiers::default() }
    }

    #[test]
    fn no_bytes_when_sgr_mouse_mode_is_off() {
        let input = basic_input(0, 0, MouseButton::Left, true);
        assert_eq!(mouse_to_bytes(input, false), None);
    }

    #[test]
    fn left_press_encodes_button_zero() {
        let input = basic_input(4, 9, MouseButton::Left, true);
        assert_eq!(mouse_to_bytes(input, true), Some(b"\x1b[<0;10;5M".to_vec()));
    }

    #[test]
    fn right_release_encodes_lowercase_m() {
        let input = basic_input(0, 0, MouseButton::Right, false);
        assert_eq!(mouse_to_bytes(input, true), Some(b"\x1b[<2;1;1m".to_vec()));
    }

    #[test]
    fn middle_button_encodes_button_one() {
        let input = basic_input(0, 0, MouseButton::Middle, true);
        assert_eq!(mouse_to_bytes(input, true), Some(b"\x1b[<1;1;1M".to_vec()));
    }

    #[test]
    fn wheel_events_encode_as_synthetic_button_presses() {
        let up = basic_input(0, 0, MouseButton::WheelUp, true);
        let down = basic_input(0, 0, MouseButton::WheelDown, true);
        assert_eq!(mouse_to_bytes(up, true), Some(b"\x1b[<64;1;1M".to_vec()));
        assert_eq!(mouse_to_bytes(down, true), Some(b"\x1b[<65;1;1M".to_vec()));
    }

    #[test]
    fn drag_and_motion_encode_bit_32_and_modifier_bits() {
        let drag = MouseInput { row:       2,
                                column:    3,
                                button:    MouseButton::Left,
                                pressed:   true,
                                motion:    true,
                                modifiers: MouseModifiers { shift:   false,
                                                            alt:     true,
                                                            control: true, }, };
        // 0 (left) + 32 (motion) + 8 (alt) + 16 (ctrl) = 56
        assert_eq!(mouse_to_bytes(drag, true), Some(b"\x1b[<56;4;3M".to_vec()));

        let hover = MouseInput { row:       1,
                                 column:    0,
                                 button:    MouseButton::None,
                                 pressed:   false,
                                 motion:    true,
                                 modifiers: MouseModifiers::default(), };
        // 3 (none) + 32 (motion) = 35
        assert_eq!(mouse_to_bytes(hover, true), Some(b"\x1b[<35;1;2M".to_vec()));
    }
}
