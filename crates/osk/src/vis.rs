//! Keyboard visibility: appearing on a text field (with deferred hiding against flicker) or on demand (button, D-Bus). Pure: time is supplied by the caller, in milliseconds.

/// Delay before hiding a keyboard that appeared on its own (focus often moves from one field to another: `deactivate` then `activate` within a few ms).
pub const HIDE_DELAY_MS: u64 = 450;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    Show,
    Hide,
    None,
}

#[derive(Default, Debug)]
pub struct Visibility {
    shown: bool,
    manual: bool,
    hide_at: Option<u64>,
}

impl Visibility {
    #[cfg(test)]
    pub fn shown(&self) -> bool {
        self.shown
    }

    pub fn show_manual(&mut self) -> Change {
        self.manual = true;
        self.hide_at = None;
        if self.shown {
            Change::None
        } else {
            self.shown = true;
            Change::Show
        }
    }

    pub fn hide(&mut self) -> Change {
        self.manual = false;
        self.hide_at = None;
        if self.shown {
            self.shown = false;
            Change::Hide
        } else {
            Change::None
        }
    }

    pub fn toggle(&mut self) -> Change {
        if self.shown {
            self.hide()
        } else {
            self.show_manual()
        }
    }

    /// A text field took focus. `auto_allowed`: automatic appearance is allowed (setting + tablet mode).
    pub fn field_focused(&mut self, auto_allowed: bool) -> Change {
        self.hide_at = None;
        if auto_allowed && !self.shown {
            self.shown = true;
            self.manual = false;
            Change::Show
        } else {
            Change::None
        }
    }

    pub fn field_left(&mut self, now_ms: u64) {
        if self.shown && !self.manual {
            self.hide_at = Some(now_ms + HIDE_DELAY_MS);
        }
    }

    pub fn tick(&mut self, now_ms: u64) -> Change {
        match self.hide_at {
            Some(t) if now_ms >= t => self.hide(),
            _ => Change::None,
        }
    }

    pub fn deadline(&self) -> Option<u64> {
        self.hide_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_show_then_delayed_hide() {
        let mut v = Visibility::default();
        assert_eq!(v.field_focused(true), Change::Show);
        v.field_left(1000);
        assert_eq!(v.tick(1000 + HIDE_DELAY_MS - 1), Change::None);
        assert_eq!(v.tick(1000 + HIDE_DELAY_MS), Change::Hide);
        assert!(!v.shown());
    }

    #[test]
    fn quick_refocus_cancels_the_hide() {
        let mut v = Visibility::default();
        v.field_focused(true);
        v.field_left(0);
        assert_eq!(v.field_focused(true), Change::None);
        assert_eq!(v.tick(10_000), Change::None);
        assert!(v.shown());
        assert_eq!(v.deadline(), None);
    }

    #[test]
    fn auto_show_respects_the_setting() {
        let mut v = Visibility::default();
        assert_eq!(v.field_focused(false), Change::None);
        assert!(!v.shown());
    }

    #[test]
    fn manual_show_survives_focus_loss_until_hidden() {
        let mut v = Visibility::default();
        assert_eq!(v.show_manual(), Change::Show);
        v.field_left(0);
        assert_eq!(v.tick(10_000), Change::None);
        assert_eq!(v.toggle(), Change::Hide);
        assert_eq!(v.toggle(), Change::Show);
        assert_eq!(v.hide(), Change::Hide);
        assert_eq!(v.hide(), Change::None);
    }

    #[test]
    fn manual_show_over_an_auto_one_pins_it() {
        let mut v = Visibility::default();
        v.field_focused(true);
        assert_eq!(v.show_manual(), Change::None);
        v.field_left(0);
        assert_eq!(v.tick(10_000), Change::None);
    }

    #[test]
    fn closing_then_new_field_shows_again() {
        let mut v = Visibility::default();
        v.field_focused(true);
        assert_eq!(v.hide(), Change::Hide);
        assert_eq!(v.field_focused(true), Change::Show);
    }
}
