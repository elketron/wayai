use crate::PhysicalKeyError;

/// A physical key by its Linux input event code (`KEY_*` in linux/input-event-codes.h), as
/// the person's keyboard reports it: the key's place, not the character it types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhysicalKey(u16);

impl PhysicalKey {
    /// The highest event code xkb can address: keycodes are event codes plus 8, up to 255.
    pub const MAX_EVDEV: u16 = 247;

    /// # Errors
    /// Returns [`PhysicalKeyError::OutOfRange`] for code 0 or one above [`Self::MAX_EVDEV`].
    pub const fn new(evdev: u16) -> Result<Self, PhysicalKeyError> {
        if evdev == 0 || evdev > Self::MAX_EVDEV {
            return Err(PhysicalKeyError::OutOfRange(evdev));
        }
        Ok(Self(evdev))
    }

    #[must_use]
    pub const fn evdev(self) -> u16 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_codes_xkb_can_address() {
        assert_eq!(PhysicalKey::new(30).unwrap().evdev(), 30);
        assert!(PhysicalKey::new(0).is_err());
        assert!(PhysicalKey::new(PhysicalKey::MAX_EVDEV).is_ok());
        assert!(PhysicalKey::new(PhysicalKey::MAX_EVDEV + 1).is_err());
    }
}
