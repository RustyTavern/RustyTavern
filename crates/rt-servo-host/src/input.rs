// SPDX-License-Identifier: AGPL-3.0-or-later

//! Turns winit input into Servo input events.
//!
//! winit and Servo both name keys and physical key codes after the W3C
//! UI Events specs, so names carry over by their text form.

use std::str::FromStr;

use servo::{
    Code, Cursor, Key, KeyState, KeyboardEvent, Location, Modifiers, MouseButton, NamedKey,
    WheelDelta, WheelMode,
};
use winit::event::{ElementState, MouseScrollDelta};
use winit::keyboard::{self as wk, KeyLocation, ModifiersState, PhysicalKey};
use winit::window::CursorIcon;

/// Pixels scrolled per wheel notch. Wheels report whole lines; the web UI
/// expects pixels, and this matches a typical three-line step.
const PIXELS_PER_LINE: f64 = 76.0;

pub(crate) fn keyboard(event: &winit::event::KeyEvent, modifiers: ModifiersState) -> KeyboardEvent {
    KeyboardEvent::new_without_event(
        match event.state {
            ElementState::Pressed => KeyState::Down,
            ElementState::Released => KeyState::Up,
        },
        key(&event.logical_key),
        code(event.physical_key),
        location(event.location),
        self::modifiers(modifiers),
        event.repeat,
        false,
    )
}

pub(crate) fn key(key: &wk::Key) -> Key {
    match key {
        wk::Key::Character(c) => Key::Character(c.to_string()),
        // winit names the space bar; the web treats it as the character " ".
        wk::Key::Named(wk::NamedKey::Space) => Key::Character(" ".into()),
        wk::Key::Named(named) => NamedKey::from_str(&format!("{named:?}"))
            .map(Key::Named)
            .unwrap_or(Key::Named(NamedKey::Unidentified)),
        wk::Key::Unidentified(_) | wk::Key::Dead(_) => Key::Named(NamedKey::Unidentified),
    }
}

pub(crate) fn code(key: PhysicalKey) -> Code {
    match key {
        PhysicalKey::Code(code) => {
            Code::from_str(&format!("{code:?}")).unwrap_or(Code::Unidentified)
        }
        PhysicalKey::Unidentified(_) => Code::Unidentified,
    }
}

fn location(location: KeyLocation) -> Location {
    match location {
        KeyLocation::Standard => Location::Standard,
        KeyLocation::Left => Location::Left,
        KeyLocation::Right => Location::Right,
        KeyLocation::Numpad => Location::Numpad,
    }
}

pub(crate) fn modifiers(state: ModifiersState) -> Modifiers {
    let mut m = Modifiers::empty();
    m.set(Modifiers::SHIFT, state.shift_key());
    m.set(Modifiers::CONTROL, state.control_key());
    m.set(Modifiers::ALT, state.alt_key());
    m.set(Modifiers::META, state.super_key());
    m
}

pub(crate) fn mouse_button(button: winit::event::MouseButton) -> Option<MouseButton> {
    use winit::event::MouseButton as W;
    Some(match button {
        W::Left => MouseButton::Primary,
        W::Middle => MouseButton::Auxiliary,
        W::Right => MouseButton::Secondary,
        W::Back => MouseButton::Back,
        W::Forward => MouseButton::Forward,
        W::Other(_) => return None,
    })
}

pub(crate) fn wheel(delta: MouseScrollDelta) -> WheelDelta {
    // Servo takes winit's sign convention (positive y scrolls up) and flips it
    // itself when scrolling.
    let (x, y) = match delta {
        MouseScrollDelta::LineDelta(x, y) => {
            (x as f64 * PIXELS_PER_LINE, y as f64 * PIXELS_PER_LINE)
        }
        MouseScrollDelta::PixelDelta(p) => (p.x, p.y),
    };
    WheelDelta {
        x,
        y,
        z: 0.0,
        mode: WheelMode::DeltaPixel,
    }
}

/// `None` hides the pointer.
pub(crate) fn cursor(cursor: Cursor) -> Option<CursorIcon> {
    Some(match cursor {
        Cursor::None => return None,
        Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        Cursor::Help => CursorIcon::Help,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Cell => CursorIcon::Cell,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Text => CursorIcon::Text,
        Cursor::VerticalText => CursorIcon::VerticalText,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Move => CursorIcon::Move,
        Cursor::NoDrop => CursorIcon::NoDrop,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::EResize => CursorIcon::EResize,
        Cursor::NResize => CursorIcon::NResize,
        Cursor::NeResize => CursorIcon::NeResize,
        Cursor::NwResize => CursorIcon::NwResize,
        Cursor::SResize => CursorIcon::SResize,
        Cursor::SeResize => CursorIcon::SeResize,
        Cursor::SwResize => CursorIcon::SwResize,
        Cursor::WResize => CursorIcon::WResize,
        Cursor::EwResize => CursorIcon::EwResize,
        Cursor::NsResize => CursorIcon::NsResize,
        Cursor::NeswResize => CursorIcon::NeswResize,
        Cursor::NwseResize => CursorIcon::NwseResize,
        Cursor::ColResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::AllScroll => CursorIcon::AllScroll,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::{KeyCode, NamedKey as WNamed};

    #[test]
    fn named_keys_carry_over() {
        for (w, s) in [
            (WNamed::Enter, NamedKey::Enter),
            (WNamed::Backspace, NamedKey::Backspace),
            (WNamed::ArrowLeft, NamedKey::ArrowLeft),
            (WNamed::Escape, NamedKey::Escape),
            (WNamed::Tab, NamedKey::Tab),
            (WNamed::PageDown, NamedKey::PageDown),
            (WNamed::F5, NamedKey::F5),
            (WNamed::Shift, NamedKey::Shift),
        ] {
            assert_eq!(key(&wk::Key::Named(w)), Key::Named(s), "{w:?}");
        }
    }

    #[test]
    fn space_is_a_character_like_on_the_web() {
        // winit reports Space as a named key; the web reports " ".
        assert_eq!(
            key(&wk::Key::Named(WNamed::Space)),
            Key::Character(" ".into())
        );
    }

    #[test]
    fn characters_and_codes_carry_over() {
        assert_eq!(
            key(&wk::Key::Character("é".into())),
            Key::Character("é".into())
        );
        assert_eq!(code(PhysicalKey::Code(KeyCode::KeyA)), Code::KeyA);
        assert_eq!(code(PhysicalKey::Code(KeyCode::Digit1)), Code::Digit1);
        assert_eq!(
            code(PhysicalKey::Code(KeyCode::NumpadEnter)),
            Code::NumpadEnter
        );
        assert_eq!(code(PhysicalKey::Code(KeyCode::ArrowUp)), Code::ArrowUp);
        assert_eq!(
            code(PhysicalKey::Code(KeyCode::ControlLeft)),
            Code::ControlLeft
        );
    }

    #[test]
    fn modifiers_map_one_to_one() {
        let m = modifiers(ModifiersState::SHIFT | ModifiersState::CONTROL);
        assert!(m.contains(Modifiers::SHIFT | Modifiers::CONTROL));
        assert!(!m.contains(Modifiers::ALT));
    }

    #[test]
    fn a_wheel_notch_scrolls_whole_pixels() {
        let d = wheel(MouseScrollDelta::LineDelta(0.0, -1.0));
        assert_eq!(d.y, -PIXELS_PER_LINE);
        assert!(matches!(d.mode, WheelMode::DeltaPixel));
    }
}
