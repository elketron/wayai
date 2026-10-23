use x11rb::connection::RequestConnection;
use x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

/// An ordinary X11 connection to Xwayland, for what the window manager connection does not
/// offer: finding which process owns a window, and putting keysyms on keycodes.
pub struct X11Clients {
    display: u32,
    /// Opened on first use, once Xwayland is surely accepting clients.
    connection: Option<RustConnection>,
    has_xres: bool,
}

impl X11Clients {
    pub fn new(display: u32) -> Self {
        Self {
            display,
            connection: None,
            has_xres: false,
        }
    }

    /// The pid of the X11 client that created `window`, from the X-Resource extension.
    /// Unlike `_NET_WM_PID`, this works for every X11 app.
    pub fn pid_of(&mut self, window: u32) -> Option<u32> {
        self.connection()?;
        if !self.has_xres {
            return None;
        }
        let connection = self.connection.as_ref()?;
        let spec = ClientIdSpec {
            client: window,
            mask: ClientIdMask::LOCAL_CLIENT_PID,
        };
        let reply = connection
            .res_query_client_ids(&[spec])
            .ok()?
            .reply()
            .ok()?;
        reply
            .ids
            .iter()
            .find(|id| id.spec.mask.contains(ClientIdMask::LOCAL_CLIENT_PID))
            .and_then(|id| id.value.first().copied())
    }

    /// Puts `keysyms[i]` on `keycodes[i]` in the X server's keyboard mapping, and returns once
    /// Xwayland has applied it, so key presses sent afterwards use it. The X server tells
    /// every X11 client about the change.
    pub fn set_keysyms(&mut self, keycodes: &[u8], keysyms: &[u32]) -> Result<(), String> {
        let connection = self
            .connection()
            .ok_or("there is no connection to Xwayland")?;
        let failed = |err: &dyn std::fmt::Display| format!("Xwayland refused the keymap: {err}");
        for (&keycode, &keysym) in keycodes.iter().zip(keysyms) {
            // Listed twice: a lone letter would be read as a lower/upper case pair, turning
            // an unshifted 'H' into 'h'.
            connection
                .change_keyboard_mapping(1, keycode, 2, &[keysym, keysym])
                .map_err(|err| failed(&err))?;
        }
        connection
            .get_input_focus()
            .map_err(|err| failed(&err))?
            .reply()
            .map_err(|err| failed(&err))?;
        Ok(())
    }

    fn connection(&mut self) -> Option<&RustConnection> {
        if self.connection.is_none() {
            self.connection = self.connect();
        }
        self.connection.as_ref()
    }

    fn connect(&mut self) -> Option<RustConnection> {
        let display = format!(":{}", self.display);
        let connection = match x11rb::connect(Some(&display)) {
            Ok((connection, _screen)) => connection,
            Err(err) => {
                tracing::warn!(%err, "cannot open a client connection to Xwayland");
                return None;
            }
        };
        self.has_xres = connection
            .extension_information(x11rb::protocol::res::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .is_some();
        if !self.has_xres {
            tracing::warn!("Xwayland lacks X-Resource; X11 windows are matched by _NET_WM_PID");
        }
        Some(connection)
    }
}
