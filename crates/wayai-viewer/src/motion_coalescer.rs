use wayai_core::PersonInput;

/// Merges pointer motion so a fast mouse does not flood the compositor: while motion piles
/// up only the latest position is kept. Everything else (buttons, wheel, keys) is passed on
/// at once, behind the pending position, so order is never changed and nothing is dropped.
#[derive(Debug, Default)]
pub struct MotionCoalescer {
    pending: Option<PersonInput>,
}

impl MotionCoalescer {
    /// The events to send now, in order, for `input`.
    pub fn push(&mut self, input: PersonInput) -> Vec<PersonInput> {
        if matches!(input, PersonInput::Move { .. }) {
            self.pending = Some(input);
            return Vec::new();
        }
        let mut now: Vec<PersonInput> = self.pending.take().into_iter().collect();
        now.push(input);
        now
    }

    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The latest pointer position not sent yet.
    pub fn take_pending(&mut self) -> Option<PersonInput> {
        self.pending.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wayai_core::{MouseButton, PhysicalKey, ScreenPoint};

    fn at(x: u32) -> PersonInput {
        PersonInput::Move {
            to: ScreenPoint::new(x, 0),
        }
    }

    fn press() -> PersonInput {
        PersonInput::Button {
            button: MouseButton::Left,
            pressed: true,
        }
    }

    fn key(pressed: bool) -> PersonInput {
        PersonInput::Key {
            key: PhysicalKey::new(30).unwrap(),
            pressed,
        }
    }

    #[test]
    fn the_latest_position_wins() {
        let mut coalescer = MotionCoalescer::default();
        assert!(coalescer.push(at(1)).is_empty());
        assert!(coalescer.push(at(2)).is_empty());
        assert!(coalescer.push(at(3)).is_empty());
        assert_eq!(coalescer.take_pending(), Some(at(3)));
        assert!(!coalescer.has_pending());
    }

    #[test]
    fn transitions_are_never_dropped_or_reordered() {
        let mut coalescer = MotionCoalescer::default();
        let mut sent = Vec::new();
        for input in [
            at(1),
            at(2),
            press(),
            at(3),
            key(true),
            key(false),
            at(4),
            at(5),
        ] {
            sent.extend(coalescer.push(input));
        }
        sent.extend(coalescer.take_pending());

        // The pointer reaches 2 before the press and 3 before the key, as it did for the
        // person; 1 and 4 were superseded.
        assert_eq!(sent, [at(2), press(), at(3), key(true), key(false), at(5)]);
    }
}
