//! First-launch player-name entry screen ([`Screen::NamePrompt`](crate::screen::Screen::NamePrompt)).
//!
//! Shown automatically before the title screen when no player name has been configured yet (and
//! after [`Screen::Setup`](crate::screen::Screen::Setup) finishes on a brand-new install). Uses
//! the round violet/pink aesthetic of [`crate::setup_ui`] and shares input sanitization with
//! [`crate::display_options`].

use wacca_game::save::{DEFAULT_PLAYER_NAME, MAX_PLAYER_NAME_LEN, sanitize_player_name};
use wacca_render::text::Align;

use crate::canvas::{Canvas, MID, Painter, hex};
use crate::chrome::{INK, PINK, WHITE};
use crate::setup_ui;
use crate::ui::{Action, GREY, View};

const FOCUS_CYAN: u32 = 0x30f0ff;
const INPUT_BG: u32 = 0x120624;
const INPUT_Y: f32 = -20.0;
const CONFIRM_Y: f32 = 185.0;
const CONFIRM_SIZE: [f32; 2] = [360.0, 74.0];

/// Appends one printable character to `buf` up to [`MAX_PLAYER_NAME_LEN`].
pub fn push_char(buf: &mut String, c: char) -> bool {
    if c.is_control() || buf.chars().count() >= MAX_PLAYER_NAME_LEN {
        return false;
    }
    buf.push(c);
    true
}

/// Removes the last character from `buf`, returning whether anything changed.
pub fn pop_char(buf: &mut String) -> bool {
    buf.pop().is_some()
}

/// State of the initial `"ENTER PLAYER NAME"` screen.
///
/// The text field starts active and empty so typing can begin right away; confirming while empty
/// applies [`DEFAULT_PLAYER_NAME`] (`"PLAYER"`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamePrompt {
    pub input: String,
}

impl NamePrompt {
    pub fn push_char(&mut self, c: char) -> bool {
        push_char(&mut self.input, c)
    }

    pub fn pop_char(&mut self) -> bool {
        pop_char(&mut self.input)
    }

    /// Trims/sanitizes the entered name, falling back to `"PLAYER"` when blank.
    pub fn finish(&mut self) -> String {
        let name = sanitize_player_name(&self.input);
        self.input = name.clone();
        name
    }
}

/// Renders the initial player-name screen in the circular Lily menu look.
pub fn view(c: Canvas, prompt: &NamePrompt, t: f32) -> View {
    let mut p = Painter::new(c);
    setup_ui::backdrop(&mut p, t);

    // Header plate matching Display Options.
    p.fill([0.0, -250.0], [560.0, 66.0], MID, INK);
    p.fill([0.0, -217.0], [560.0, 3.0], MID, PINK);
    p.text(
        "ENTER PLAYER NAME",
        [0.0, -250.0],
        24.0,
        PINK,
        Align::Center,
    );

    p.text(
        "Choose the name shown on your player plate.",
        [0.0, -145.0],
        16.0,
        WHITE,
        Align::Center,
    );

    // Always-active input box with cyan focus frame and visible `|` cursor.
    p.fill([0.0, INPUT_Y], [560.0, 92.0], MID, hex(FOCUS_CYAN, 1.0));
    p.fill([0.0, INPUT_Y], [552.0, 84.0], MID, INK);
    p.fill([0.0, INPUT_Y], [540.0, 72.0], MID, hex(INPUT_BG, 1.0));
    p.text_fit(
        format!("{}|", prompt.input),
        [0.0, INPUT_Y],
        28.0,
        WHITE,
        Align::Center,
        Some(500.0),
    );

    let hint =
        format!("LEAVE EMPTY FOR \"{DEFAULT_PLAYER_NAME}\" (MAX {MAX_PLAYER_NAME_LEN} CHARS)");
    p.text(hint, [0.0, 56.0], 13.0, GREY, Align::Center);
    p.text(
        "TYPE NAME - ENTER OR CONFIRM TO CONTINUE",
        [0.0, 92.0],
        12.0,
        hex(0xd8d8f0, 0.85),
        Align::Center,
    );

    // Centered primary CONFIRM button for mouse and touch.
    p.fill([0.0, CONFIRM_Y], CONFIRM_SIZE, MID, PINK);
    p.text("CONFIRM", [0.0, CONFIRM_Y], 22.0, WHITE, Align::Center);
    p.button([0.0, CONFIRM_Y], CONFIRM_SIZE, Action::Confirm);

    p.circle_mask();
    p.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::CIRCLE_R;

    #[test]
    fn empty_input_defaults_to_player_and_caps_at_max_len() {
        let mut p = NamePrompt::default();
        assert_eq!(p.finish(), DEFAULT_PLAYER_NAME);

        let mut p = NamePrompt::default();
        assert!(!p.push_char('\n'));
        assert!(!p.push_char('\x1b'));
        for ch in "YaKiZu_1234567890_EXTRA".chars() {
            let _ = p.push_char(ch);
        }
        assert_eq!(p.input.chars().count(), MAX_PLAYER_NAME_LEN);
        assert!(!p.push_char('Z'));
        assert!(p.pop_char());
        assert_eq!(p.input.chars().count(), MAX_PLAYER_NAME_LEN - 1);
        assert_eq!(p.finish(), "YaKiZu_12345678");

        let mut trimmed = NamePrompt {
            input: "  AKIRA  ".into(),
        };
        assert_eq!(trimmed.finish(), "AKIRA");
    }

    #[test]
    fn view_shows_active_cursor_and_tappable_confirm_button_inside_circle() {
        let mut prompt = NamePrompt::default();
        let c = Canvas::fit(1920.0, 1080.0);
        let empty = view(c, &prompt, 0.5);
        let texts = empty.texts();
        assert!(texts.contains(&"ENTER PLAYER NAME"));
        assert!(texts.contains(&"CONFIRM"));
        assert!(texts.contains(&"|"));
        assert_eq!(empty.hit(c.pt([0.0, CONFIRM_Y])), Some(Action::Confirm));
        assert_eq!(empty.hit(c.pt([0.0, INPUT_Y])), None);

        for ch in "YAKI".chars() {
            assert!(prompt.push_char(ch));
        }
        let filled = view(c, &prompt, 1.0);
        assert!(filled.texts().contains(&"YAKI|"));

        // Confirm button fits comfortably inside the main circle.
        let half_w = CONFIRM_SIZE[0] / 2.0;
        let bot_y = CONFIRM_Y + CONFIRM_SIZE[1] / 2.0;
        assert!(half_w.hypot(bot_y) < CIRCLE_R);
    }
}
