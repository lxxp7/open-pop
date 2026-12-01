//! "Sticky" modifiers: single press = once, double press = locked, hold (multi-touch) = only for the duration of the press.
//!
//! Pure: time is supplied by the caller (milliseconds), no global state.

use crate::layout::ModKey;

pub const DOUBLE_TAP_MS: u64 = 450;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ModSet(u8);

impl ModSet {
    pub const NONE: ModSet = ModSet(0);

    fn bit(m: ModKey) -> u8 {
        1 << (m as u8)
    }

    pub fn with(self, m: ModKey) -> ModSet {
        ModSet(self.0 | Self::bit(m))
    }

    pub fn without(self, m: ModKey) -> ModSet {
        ModSet(self.0 & !Self::bit(m))
    }

    pub fn has(self, m: ModKey) -> bool {
        self.0 & Self::bit(m) != 0
    }

    #[cfg(test)]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// True if a modifier that changes the **command** (not the text) is active: Ctrl, Alt or Super. The text can then no longer be committed by the input method, virtual keys are needed.
    pub fn has_command(self) -> bool {
        self.has(ModKey::Ctrl) || self.has(ModKey::Alt) || self.has(ModKey::Super)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Stick {
    #[default]
    Off,
    Once,
    Locked,
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    stick: Stick,
    held: bool,
    used: bool,
    /// State before the press (restored after a "used" hold).
    before: Stick,
    last_tap: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Mods {
    slots: [Slot; 6],
}

impl Mods {
    fn slot(&mut self, m: ModKey) -> &mut Slot {
        &mut self.slots[m as usize]
    }

    pub fn stick(&self, m: ModKey) -> Stick {
        self.slots[m as usize].stick
    }

    pub fn is_active(&self, m: ModKey) -> bool {
        let s = &self.slots[m as usize];
        s.held || s.stick != Stick::Off
    }

    pub fn effective(&self) -> ModSet {
        ModKey::ALL
            .into_iter()
            .filter(|m| self.is_active(*m))
            .fold(ModSet::NONE, ModSet::with)
    }

    pub fn press(&mut self, m: ModKey) {
        let s = self.slot(m);
        s.held = true;
        s.used = false;
        s.before = s.stick;
    }

    /// Finger lifted: used hold = back to the previous state (lock kept, "once" consumed); otherwise a simple press.
    pub fn release(&mut self, m: ModKey, now_ms: u64) {
        let s = self.slot(m);
        if !s.held {
            return;
        }
        s.held = false;
        if s.used {
            s.stick = if s.before == Stick::Locked {
                Stick::Locked
            } else {
                Stick::Off
            };
            return;
        }
        s.stick = match (m, s.stick) {
            (ModKey::Caps, Stick::Off) => Stick::Locked,
            (ModKey::Caps, _) => Stick::Off,
            (_, Stick::Off) => Stick::Once,
            (_, Stick::Once) => {
                if s.last_tap
                    .is_some_and(|t| now_ms.saturating_sub(t) <= DOUBLE_TAP_MS)
                {
                    Stick::Locked
                } else {
                    Stick::Off
                }
            }
            (_, Stick::Locked) => Stick::Off,
        };
        s.last_tap = Some(now_ms);
    }

    /// An ordinary key was just typed: marks held modifiers as "used" and consumes the "once" ones. Call **after** reading [`Mods::effective`] for this key.
    pub fn key_typed(&mut self) {
        for s in &mut self.slots {
            if s.held {
                s.used = true;
            } else if s.stick == Stick::Once {
                s.stick = Stick::Off;
            }
        }
    }

    pub fn set_once(&mut self, m: ModKey) {
        let s = self.slot(m);
        if s.stick == Stick::Off {
            s.stick = Stick::Once;
        }
    }

    pub fn reset(&mut self) {
        self.slots = Default::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ModKey::*;

    fn tap(m: &mut Mods, k: ModKey, t: u64) {
        m.press(k);
        m.release(k, t);
    }

    #[test]
    fn single_tap_is_once_and_consumed_by_a_key() {
        let mut m = Mods::default();
        tap(&mut m, Shift, 0);
        assert_eq!(m.stick(Shift), Stick::Once);
        assert!(m.effective().has(Shift));
        m.key_typed();
        assert_eq!(m.stick(Shift), Stick::Off);
        assert!(m.effective().is_empty());
    }

    #[test]
    fn double_tap_locks_and_third_unlocks() {
        let mut m = Mods::default();
        tap(&mut m, Shift, 0);
        tap(&mut m, Shift, 200);
        assert_eq!(m.stick(Shift), Stick::Locked);
        m.key_typed();
        assert_eq!(m.stick(Shift), Stick::Locked);
        tap(&mut m, Shift, 5000);
        assert_eq!(m.stick(Shift), Stick::Off);
    }

    #[test]
    fn slow_second_tap_cancels() {
        let mut m = Mods::default();
        tap(&mut m, Shift, 0);
        tap(&mut m, Shift, DOUBLE_TAP_MS + 100);
        assert_eq!(m.stick(Shift), Stick::Off);
    }

    #[test]
    fn caps_toggles_and_survives_keys() {
        let mut m = Mods::default();
        tap(&mut m, Caps, 0);
        assert_eq!(m.stick(Caps), Stick::Locked);
        m.key_typed();
        assert!(m.effective().has(Caps));
        tap(&mut m, Caps, 1000);
        assert_eq!(m.stick(Caps), Stick::Off);
    }

    #[test]
    fn hold_then_type_is_a_chord_and_does_not_stick() {
        let mut m = Mods::default();
        m.press(Shift);
        assert!(m.effective().has(Shift));
        m.key_typed();
        assert!(m.effective().has(Shift), "still held");
        m.release(Shift, 100);
        assert_eq!(m.stick(Shift), Stick::Off);
        assert!(m.effective().is_empty());
    }

    #[test]
    fn hold_on_locked_keeps_the_lock() {
        let mut m = Mods::default();
        tap(&mut m, Ctrl, 0);
        tap(&mut m, Ctrl, 100);
        assert_eq!(m.stick(Ctrl), Stick::Locked);
        m.press(Ctrl);
        m.key_typed();
        m.release(Ctrl, 900);
        assert_eq!(m.stick(Ctrl), Stick::Locked);
    }

    #[test]
    fn command_detection_and_reset() {
        let mut m = Mods::default();
        tap(&mut m, Ctrl, 0);
        assert!(m.effective().has_command());
        tap(&mut m, AltGr, 0);
        assert!(m.effective().has(AltGr));
        m.reset();
        assert!(m.effective().is_empty());
        assert!(!ModSet::NONE.with(Shift).has_command());
    }

    #[test]
    fn set_once_does_not_override_a_lock() {
        let mut m = Mods::default();
        m.set_once(Shift);
        assert_eq!(m.stick(Shift), Stick::Once);
        let mut l = Mods::default();
        tap(&mut l, Shift, 0);
        tap(&mut l, Shift, 50);
        l.set_once(Shift);
        assert_eq!(l.stick(Shift), Stick::Locked);
    }
}
