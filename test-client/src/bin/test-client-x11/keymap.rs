use anyhow::Result;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::ConnectionExt;
use x11rb::rust_connection::RustConnection;

/// The server's keycode to keysym table. Refetched on `MappingNotify`, which Xwayland sends
/// whenever wayai switches the agent keyboard's keymap.
pub struct Keymap {
    min_keycode: u8,
    per_keycode: u8,
    keysyms: Vec<u32>,
}

impl Keymap {
    pub fn fetch(connection: &RustConnection) -> Result<Self> {
        let setup = connection.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let reply = connection
            .get_keyboard_mapping(min, max - min + 1)?
            .reply()?;
        Ok(Self {
            min_keycode: min,
            per_keycode: reply.keysyms_per_keycode,
            keysyms: reply.keysyms,
        })
    }

    /// The keysym for `keycode`, on the Shift level if `shift` and that level is set.
    pub fn keysym(&self, keycode: u8, shift: bool) -> u32 {
        let Some(row) = keycode.checked_sub(self.min_keycode) else {
            return 0;
        };
        let start = usize::from(row) * usize::from(self.per_keycode);
        let syms = self
            .keysyms
            .get(start..start + usize::from(self.per_keycode));
        let column = |index: usize| syms.and_then(|s| s.get(index).copied()).unwrap_or(0);
        let shifted = column(1);
        if shift && shifted != 0 {
            shifted
        } else {
            column(0)
        }
    }
}
