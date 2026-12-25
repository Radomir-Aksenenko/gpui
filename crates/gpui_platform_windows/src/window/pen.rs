use gpui::{MouseButton, NavigationDirection, Pixels, Point, px};
use smallvec::SmallVec;
use windows::Win32::{
    Foundation::LPARAM,
    UI::Input::Pointer::{
        POINTER_BUTTON_CHANGE_TYPE, POINTER_CHANGE_FIFTHBUTTON_DOWN, POINTER_CHANGE_FIFTHBUTTON_UP,
        POINTER_CHANGE_FIRSTBUTTON_DOWN, POINTER_CHANGE_FIRSTBUTTON_UP,
        POINTER_CHANGE_FOURTHBUTTON_DOWN, POINTER_CHANGE_FOURTHBUTTON_UP,
        POINTER_CHANGE_SECONDBUTTON_DOWN, POINTER_CHANGE_SECONDBUTTON_UP,
        POINTER_CHANGE_THIRDBUTTON_DOWN, POINTER_CHANGE_THIRDBUTTON_UP, POINTER_FLAG_CANCELED,
        POINTER_FLAG_FIFTHBUTTON, POINTER_FLAG_FIRSTBUTTON, POINTER_FLAG_FOURTHBUTTON,
        POINTER_FLAG_INRANGE, POINTER_FLAG_SECONDBUTTON, POINTER_FLAG_THIRDBUTTON, POINTER_FLAGS,
        POINTER_INFO,
    },
    UI::WindowsAndMessaging::{
        WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERENTER, WM_POINTERLEAVE, WM_POINTERUP,
        WM_POINTERUPDATE,
    },
};

use crate::window::events::{MOUSE_BUTTONS, mouse_button_bit};

/// Microsoft tags mouse messages synthesized from pen or touch input with `0xFF515700`.
/// Bit `0x80` distinguishes touch (`0xFF515780`) from pen (`0xFF515700`).
const MI_WP_PEN_SIGNATURE: u32 = 0xFF51_5700;
const MI_WP_PEN_MASK: u32 = 0xFFFF_FF80;

pub(super) fn is_promoted_pen_message(extra_info: LPARAM) -> bool {
    (extra_info.0 as u32 & MI_WP_PEN_MASK) == MI_WP_PEN_SIGNATURE
}

pub(super) fn pointer_button_change(
    change: POINTER_BUTTON_CHANGE_TYPE,
) -> Option<(MouseButton, bool)> {
    match change {
        POINTER_CHANGE_FIRSTBUTTON_DOWN => Some((MouseButton::Left, true)),
        POINTER_CHANGE_FIRSTBUTTON_UP => Some((MouseButton::Left, false)),
        POINTER_CHANGE_SECONDBUTTON_DOWN => Some((MouseButton::Right, true)),
        POINTER_CHANGE_SECONDBUTTON_UP => Some((MouseButton::Right, false)),
        POINTER_CHANGE_THIRDBUTTON_DOWN => Some((MouseButton::Middle, true)),
        POINTER_CHANGE_THIRDBUTTON_UP => Some((MouseButton::Middle, false)),
        POINTER_CHANGE_FOURTHBUTTON_DOWN => {
            Some((MouseButton::Navigate(NavigationDirection::Back), true))
        }
        POINTER_CHANGE_FOURTHBUTTON_UP => {
            Some((MouseButton::Navigate(NavigationDirection::Back), false))
        }
        POINTER_CHANGE_FIFTHBUTTON_DOWN => {
            Some((MouseButton::Navigate(NavigationDirection::Forward), true))
        }
        POINTER_CHANGE_FIFTHBUTTON_UP => {
            Some((MouseButton::Navigate(NavigationDirection::Forward), false))
        }
        _ => None,
    }
}

pub(super) fn pointer_pressed_button(flags: POINTER_FLAGS) -> Option<MouseButton> {
    [
        (POINTER_FLAG_FIRSTBUTTON, MouseButton::Left),
        (POINTER_FLAG_SECONDBUTTON, MouseButton::Right),
        (POINTER_FLAG_THIRDBUTTON, MouseButton::Middle),
        (
            POINTER_FLAG_FOURTHBUTTON,
            MouseButton::Navigate(NavigationDirection::Back),
        ),
        (
            POINTER_FLAG_FIFTHBUTTON,
            MouseButton::Navigate(NavigationDirection::Forward),
        ),
    ]
    .into_iter()
    .find_map(|(flag, button)| flags.contains(flag).then_some(button))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum PenAction {
    Move {
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
    },
    Down {
        button: MouseButton,
        position: Point<Pixels>,
    },
    Up {
        button: MouseButton,
        position: Point<Pixels>,
        canceled: bool,
    },
    Exit {
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
    },
}

#[derive(Default)]
pub(super) struct PenState {
    active_pointer_id: Option<u32>,
    pressed_buttons: u8,
    last_position: Point<Pixels>,
}

impl PenState {
    pub(super) fn is_active(&self) -> bool {
        self.active_pointer_id.is_some()
    }

    fn pressed_button(&self) -> Option<MouseButton> {
        MOUSE_BUTTONS
            .into_iter()
            .find(|button| self.pressed_buttons & mouse_button_bit(*button) != 0)
    }

    fn cancel_pressed(&mut self, actions: &mut SmallVec<[PenAction; 4]>) {
        let buttons = std::mem::take(&mut self.pressed_buttons);
        for button in MOUSE_BUTTONS {
            if buttons & mouse_button_bit(button) != 0 {
                // Match WM_CAPTURECHANGED (gpui#615): off-window position avoids clicking a hitbox.
                actions.push(PenAction::Up {
                    button,
                    position: gpui::point(px(-1.), px(-1.)),
                    canceled: true,
                });
            }
        }
    }

    pub(super) fn cancel_active(&mut self) -> SmallVec<[PenAction; 4]> {
        let mut actions = SmallVec::new();
        if self.active_pointer_id.take().is_some() {
            self.cancel_pressed(&mut actions);
            actions.push(PenAction::Exit {
                position: self.last_position,
                pressed_button: None,
            });
        }
        actions
    }

    pub(super) fn handle_event(
        &mut self,
        msg: u32,
        pointer_id: u32,
        info: &POINTER_INFO,
        position: Point<Pixels>,
        was_hovered: bool,
    ) -> SmallVec<[PenAction; 4]> {
        let mut actions = SmallVec::new();

        if msg == WM_POINTERCAPTURECHANGED {
            if self.active_pointer_id == Some(pointer_id) {
                self.cancel_pressed(&mut actions);
                self.active_pointer_id = None;
                actions.push(PenAction::Exit {
                    position: self.last_position,
                    pressed_button: None,
                });
            }
            return actions;
        }

        if let Some(active) = self.active_pointer_id
            && active != pointer_id
            && self.pressed_buttons != 0
        {
            return actions;
        }

        if info.pointerFlags.contains(POINTER_FLAG_CANCELED) {
            if self.active_pointer_id == Some(pointer_id) {
                self.cancel_pressed(&mut actions);
                self.active_pointer_id = None;
                actions.push(PenAction::Exit {
                    position: self.last_position,
                    pressed_button: None,
                });
            }
            return actions;
        }

        if msg == WM_POINTERLEAVE {
            if self.active_pointer_id == Some(pointer_id) && self.pressed_buttons == 0 {
                self.active_pointer_id = None;
                actions.push(PenAction::Exit {
                    position: self.last_position,
                    pressed_button: None,
                });
            }
            return actions;
        }

        let previous_position = self.last_position;
        self.active_pointer_id = Some(pointer_id);
        self.last_position = position;

        match msg {
            WM_POINTERENTER => {
                let pressed_button = self
                    .pressed_button()
                    .or_else(|| pointer_pressed_button(info.pointerFlags));
                if !was_hovered || pressed_button.is_some() || position != previous_position {
                    actions.push(PenAction::Move {
                        position,
                        pressed_button,
                    });
                }
            }
            WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP => {
                if let Some((button, is_down)) = pointer_button_change(info.ButtonChangeType) {
                    let bit = mouse_button_bit(button);
                    if is_down {
                        if self.pressed_buttons & bit == 0 {
                            self.pressed_buttons |= bit;
                            actions.push(PenAction::Down { button, position });
                        }
                    } else if self.pressed_buttons & bit != 0 {
                        self.pressed_buttons &= !bit;
                        actions.push(PenAction::Up {
                            button,
                            position,
                            canceled: false,
                        });
                    }
                } else {
                    let pressed_button = self.pressed_button();
                    if !was_hovered || pressed_button.is_some() || position != previous_position {
                        actions.push(PenAction::Move {
                            position,
                            pressed_button,
                        });
                    }
                }
                if msg == WM_POINTERUP && !info.pointerFlags.contains(POINTER_FLAG_INRANGE) {
                    self.cancel_pressed(&mut actions);
                    self.active_pointer_id = None;
                }
            }
            _ => {}
        }

        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::point;
    use windows::Win32::UI::Input::Pointer::POINTER_CHANGE_NONE;

    fn info(flags: POINTER_FLAGS, change: POINTER_BUTTON_CHANGE_TYPE) -> POINTER_INFO {
        POINTER_INFO {
            pointerFlags: flags,
            ButtonChangeType: change,
            ..Default::default()
        }
    }

    #[test]
    fn promoted_signature_matches_pen_and_not_touch_or_mouse() {
        assert!(is_promoted_pen_message(LPARAM(0xFF51_5700u32 as isize)));
        assert!(is_promoted_pen_message(LPARAM(0xFF51_5701u32 as isize)));
        assert!(is_promoted_pen_message(LPARAM(-11_446_528))); // sign-extended 0xFFFF_FFFF_FF51_5700
        assert!(!is_promoted_pen_message(LPARAM(0xFF51_5780u32 as isize))); // touch
        assert!(!is_promoted_pen_message(LPARAM(0xFF51_5781u32 as isize))); // touch
        assert!(!is_promoted_pen_message(LPARAM(0))); // mouse
    }

    #[test]
    fn hover_click_drag_release_and_leave() {
        let mut pen = PenState::default();
        assert!(!pen.is_active());

        let enter = pen.handle_event(
            WM_POINTERENTER,
            1,
            &info(POINTER_FLAG_INRANGE, POINTER_CHANGE_NONE),
            point(px(10.), px(20.)),
            false,
        );
        assert!(pen.is_active());
        assert_eq!(
            enter.as_slice(),
            &[PenAction::Move {
                position: point(px(10.), px(20.)),
                pressed_button: None,
            }]
        );

        // Duplicate zero-delta hover move is suppressed.
        let dup = pen.handle_event(
            WM_POINTERUPDATE,
            1,
            &info(POINTER_FLAG_INRANGE, POINTER_CHANGE_NONE),
            point(px(10.), px(20.)),
            true,
        );
        assert!(dup.is_empty());

        let down = pen.handle_event(
            WM_POINTERDOWN,
            1,
            &info(
                POINTER_FLAG_INRANGE | POINTER_FLAG_FIRSTBUTTON,
                POINTER_CHANGE_FIRSTBUTTON_DOWN,
            ),
            point(px(10.), px(20.)),
            true,
        );
        assert_eq!(
            down.as_slice(),
            &[PenAction::Down {
                button: MouseButton::Left,
                position: point(px(10.), px(20.)),
            }]
        );

        let drag = pen.handle_event(
            WM_POINTERUPDATE,
            1,
            &info(
                POINTER_FLAG_INRANGE | POINTER_FLAG_FIRSTBUTTON,
                POINTER_CHANGE_NONE,
            ),
            point(px(30.), px(40.)),
            true,
        );
        assert_eq!(
            drag.as_slice(),
            &[PenAction::Move {
                position: point(px(30.), px(40.)),
                pressed_button: Some(MouseButton::Left),
            }]
        );

        let up = pen.handle_event(
            WM_POINTERUP,
            1,
            &info(POINTER_FLAG_INRANGE, POINTER_CHANGE_FIRSTBUTTON_UP),
            point(px(30.), px(40.)),
            true,
        );
        assert!(pen.is_active());
        assert_eq!(
            up.as_slice(),
            &[PenAction::Up {
                button: MouseButton::Left,
                position: point(px(30.), px(40.)),
                canceled: false,
            }]
        );

        let leave = pen.handle_event(
            WM_POINTERLEAVE,
            1,
            &info(POINTER_FLAGS(0), POINTER_CHANGE_NONE),
            point(px(30.), px(40.)),
            true,
        );
        assert!(!pen.is_active());
        assert_eq!(
            leave.as_slice(),
            &[PenAction::Exit {
                position: point(px(30.), px(40.)),
                pressed_button: None,
            }]
        );
    }

    #[test]
    fn barrel_button_during_hover_and_unmatched_up_ignored() {
        let mut pen = PenState::default();

        // An unmatched release from a stroke that started outside must not emit a phantom click.
        let orphan = pen.handle_event(
            WM_POINTERUP,
            7,
            &info(POINTER_FLAGS(0), POINTER_CHANGE_SECONDBUTTON_UP),
            point(px(5.), px(5.)),
            false,
        );
        assert!(orphan.is_empty());
        assert!(!pen.is_active());

        let barrel_down = pen.handle_event(
            WM_POINTERUPDATE,
            7,
            &info(
                POINTER_FLAG_INRANGE | POINTER_FLAG_SECONDBUTTON,
                POINTER_CHANGE_SECONDBUTTON_DOWN,
            ),
            point(px(15.), px(25.)),
            true,
        );
        assert_eq!(
            barrel_down.as_slice(),
            &[PenAction::Down {
                button: MouseButton::Right,
                position: point(px(15.), px(25.)),
            }]
        );

        let barrel_up = pen.handle_event(
            WM_POINTERUPDATE,
            7,
            &info(POINTER_FLAG_INRANGE, POINTER_CHANGE_SECONDBUTTON_UP),
            point(px(15.), px(25.)),
            true,
        );
        assert_eq!(
            barrel_up.as_slice(),
            &[PenAction::Up {
                button: MouseButton::Right,
                position: point(px(15.), px(25.)),
                canceled: false,
            }]
        );
    }

    #[test]
    fn secondary_pointer_cannot_interrupt_active_drag() {
        let mut pen = PenState::default();
        pen.handle_event(
            WM_POINTERDOWN,
            1,
            &info(
                POINTER_FLAG_INRANGE | POINTER_FLAG_FIRSTBUTTON,
                POINTER_CHANGE_FIRSTBUTTON_DOWN,
            ),
            point(px(10.), px(10.)),
            true,
        );

        let ignored = pen.handle_event(
            WM_POINTERDOWN,
            2,
            &info(
                POINTER_FLAG_INRANGE | POINTER_FLAG_FIRSTBUTTON,
                POINTER_CHANGE_FIRSTBUTTON_DOWN,
            ),
            point(px(90.), px(90.)),
            true,
        );
        assert!(ignored.is_empty());
        assert_eq!(pen.active_pointer_id, Some(1));
        assert_eq!(pen.pressed_button(), Some(MouseButton::Left));
    }

    #[test]
    fn cancel_and_capture_changed_release_held_buttons_and_exit() {
        for (msg, flags) in [
            (WM_POINTERUPDATE, POINTER_FLAG_CANCELED),
            (WM_POINTERCAPTURECHANGED, POINTER_FLAGS(0)),
            (WM_POINTERLEAVE, POINTER_FLAG_CANCELED),
        ] {
            let mut pen = PenState::default();
            pen.handle_event(
                WM_POINTERDOWN,
                3,
                &info(
                    POINTER_FLAG_INRANGE | POINTER_FLAG_FIRSTBUTTON,
                    POINTER_CHANGE_FIRSTBUTTON_DOWN,
                ),
                point(px(12.), px(34.)),
                true,
            );
            pen.handle_event(
                WM_POINTERUPDATE,
                3,
                &info(
                    POINTER_FLAG_INRANGE | POINTER_FLAG_FIRSTBUTTON | POINTER_FLAG_SECONDBUTTON,
                    POINTER_CHANGE_SECONDBUTTON_DOWN,
                ),
                point(px(12.), px(34.)),
                true,
            );

            let out = pen.handle_event(
                msg,
                3,
                &info(flags, POINTER_CHANGE_NONE),
                point(px(12.), px(34.)),
                true,
            );
            assert!(!pen.is_active());
            assert_eq!(
                out.as_slice(),
                &[
                    PenAction::Up {
                        button: MouseButton::Left,
                        position: point(px(-1.), px(-1.)),
                        canceled: true,
                    },
                    PenAction::Up {
                        button: MouseButton::Right,
                        position: point(px(-1.), px(-1.)),
                        canceled: true,
                    },
                    PenAction::Exit {
                        position: point(px(12.), px(34.)),
                        pressed_button: None,
                    },
                ]
            );
        }
    }

    #[test]
    fn leave_while_button_held_preserves_drag_and_up_out_of_range_clears_active() {
        let mut pen = PenState::default();
        pen.handle_event(
            WM_POINTERDOWN,
            4,
            &info(
                POINTER_FLAG_INRANGE | POINTER_FLAG_FIRSTBUTTON,
                POINTER_CHANGE_FIRSTBUTTON_DOWN,
            ),
            point(px(5.), px(5.)),
            true,
        );

        let leave = pen.handle_event(
            WM_POINTERLEAVE,
            4,
            &info(POINTER_FLAG_FIRSTBUTTON, POINTER_CHANGE_NONE),
            point(px(5.), px(5.)),
            true,
        );
        assert!(leave.is_empty());
        assert!(pen.is_active());

        let up = pen.handle_event(
            WM_POINTERUP,
            4,
            &info(POINTER_FLAGS(0), POINTER_CHANGE_FIRSTBUTTON_UP),
            point(px(80.), px(90.)),
            true,
        );
        assert!(!pen.is_active());
        assert_eq!(
            up.as_slice(),
            &[PenAction::Up {
                button: MouseButton::Left,
                position: point(px(80.), px(90.)),
                canceled: false,
            }]
        );
    }

    #[test]
    fn extra_pointer_buttons_map_cleanly() {
        assert_eq!(
            pointer_button_change(POINTER_CHANGE_THIRDBUTTON_DOWN),
            Some((MouseButton::Middle, true))
        );
        assert_eq!(
            pointer_button_change(POINTER_CHANGE_THIRDBUTTON_UP),
            Some((MouseButton::Middle, false))
        );
        assert_eq!(
            pointer_button_change(POINTER_CHANGE_FOURTHBUTTON_DOWN),
            Some((MouseButton::Navigate(NavigationDirection::Back), true))
        );
        assert_eq!(
            pointer_button_change(POINTER_CHANGE_FOURTHBUTTON_UP),
            Some((MouseButton::Navigate(NavigationDirection::Back), false))
        );
        assert_eq!(
            pointer_button_change(POINTER_CHANGE_FIFTHBUTTON_DOWN),
            Some((MouseButton::Navigate(NavigationDirection::Forward), true))
        );
        assert_eq!(
            pointer_button_change(POINTER_CHANGE_FIFTHBUTTON_UP),
            Some((MouseButton::Navigate(NavigationDirection::Forward), false))
        );
        assert_eq!(
            pointer_pressed_button(POINTER_FLAG_FIFTHBUTTON),
            Some(MouseButton::Navigate(NavigationDirection::Forward))
        );
        assert_eq!(pointer_pressed_button(POINTER_FLAGS(0)), None);
    }
}
