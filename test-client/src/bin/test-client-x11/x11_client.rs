use anyhow::{Context, Result};
use smithay_client_toolkit::seat::keyboard::Keysym;
use test_client::clipboard::ClipboardTask;
use test_client::event::{ClientEvent, emit};
use test_client::pattern;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ChangeGCAux, ConnectionExt, CreateGCAux, CreateWindowAux, EventMask, KeyButMask,
    PropMode, Rectangle, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::keymap::Keymap;
use crate::x11_clipboard::X11Clipboard;

const TITLE: &[u8] = b"wayai test-client-x11";
/// Linux `BTN_*` codes for X11 buttons 1 (left), 2 (middle) and 3 (right).
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

pub struct X11Client {
    connection: RustConnection,
    root: u32,
    white_pixel: u32,
    window: u32,
    gc: u32,
    width: u16,
    height: u16,
    keymap: Keymap,
    clipboard: X11Clipboard,
    /// Whether the clipboard task has started; it waits for the first draw.
    clipboard_started: bool,
    secondary_kind: Option<String>,
    secondary: Option<(u32, u16, u16)>,
}

impl X11Client {
    pub fn connect(clipboard: ClipboardTask, secondary_kind: Option<String>) -> Result<Self> {
        let (connection, screen) = x11rb::connect(None).context("connect to DISPLAY")?;
        let screen = connection.setup().roots[screen].clone();
        let window = connection.generate_id()?;
        let gc = connection.generate_id()?;
        let events = EventMask::EXPOSURE
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS
            | EventMask::KEY_RELEASE
            | EventMask::ENTER_WINDOW
            | EventMask::FOCUS_CHANGE;
        let aux = CreateWindowAux::new()
            .background_pixel(screen.black_pixel)
            .event_mask(events);
        connection.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            screen.root,
            0,
            0,
            256,
            256,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &aux,
        )?;
        connection.create_gc(gc, window, &CreateGCAux::new())?;
        connection.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            TITLE,
        )?;
        connection.map_window(window)?;
        connection.flush()?;
        let keymap = Keymap::fetch(&connection)?;
        let clipboard = X11Clipboard::new(&connection, clipboard)?;
        Ok(Self {
            connection,
            root: screen.root,
            white_pixel: screen.white_pixel,
            window,
            gc,
            width: 256,
            height: 256,
            keymap,
            clipboard,
            clipboard_started: false,
            secondary_kind,
            secondary: None,
        })
    }

    pub fn run(&mut self) -> Result<()> {
        loop {
            let event = self.connection.wait_for_event()?;
            self.handle(&event)?;
            if let Err(err) = self.clipboard_step(&event) {
                emit(&ClientEvent::Error {
                    message: format!("{err:#}"),
                });
            }
        }
    }

    fn handle(&mut self, event: &Event) -> Result<()> {
        match event {
            Event::ConfigureNotify(e) => self.on_configure(e.window, e.width, e.height),
            Event::Expose(e) if e.count == 0 => self.on_expose(e.window)?,
            Event::EnterNotify(e) => emit(&ClientEvent::PointerEnter {
                x: e.event_x.into(),
                y: e.event_y.into(),
            }),
            Event::MotionNotify(e) => emit(&ClientEvent::PointerMotion {
                x: e.event_x.into(),
                y: e.event_y.into(),
            }),
            Event::ButtonPress(e) => report_button(e.detail, true, e.event_x, e.event_y),
            Event::ButtonRelease(e) => report_button(e.detail, false, e.event_x, e.event_y),
            Event::KeyPress(e) => {
                emit(&modifiers_event(e.state));
                emit(&self.key_event(e.detail, e.state, true));
            }
            Event::KeyRelease(e) => emit(&self.key_event(e.detail, e.state, false)),
            Event::FocusIn(_) => emit(&ClientEvent::KeyboardEnter),
            Event::MappingNotify(e) => {
                tracing::debug!(request = ?e.request, "keyboard mapping changed");
                self.keymap = Keymap::fetch(&self.connection)?;
            }
            other => tracing::debug!(?other, "unhandled event"),
        }
        Ok(())
    }

    /// Runs the clipboard task: started after the first draw, then driven by selection
    /// events.
    fn clipboard_step(&mut self, event: &Event) -> Result<()> {
        match event {
            Event::Expose(_) if !self.clipboard_started => {
                self.clipboard_started = true;
                self.clipboard.start(&self.connection, self.window)
            }
            Event::SelectionRequest(request) => {
                self.clipboard.on_request(&self.connection, request)
            }
            Event::SelectionNotify(notify) => {
                self.clipboard
                    .on_notify(&self.connection, self.window, notify)
            }
            _ => Ok(()),
        }
    }

    /// Fills the window with the quadrant pattern, split at exactly half its size.
    fn draw(&self) -> Result<()> {
        let (w, h) = (self.width, self.height);
        let (left, top) = (w / 2, h / 2);
        let quadrants = [
            (pattern::TOP_LEFT, 0, 0, left, top),
            (pattern::TOP_RIGHT, left, 0, w - left, top),
            (pattern::BOTTOM_LEFT, 0, top, left, h - top),
            (pattern::BOTTOM_RIGHT, left, top, w - left, h - top),
        ];
        for (color, x, y, width, height) in quadrants {
            let aux = ChangeGCAux::new().foreground(pixel(color));
            self.connection.change_gc(self.gc, &aux)?;
            let rect = Rectangle {
                x: i16::try_from(x)?,
                y: i16::try_from(y)?,
                width,
                height,
            };
            self.connection
                .poly_fill_rectangle(self.window, self.gc, &[rect])?;
        }
        self.connection.flush()?;
        emit(&ClientEvent::Drew {
            width: w.into(),
            height: h.into(),
        });
        Ok(())
    }

    fn on_configure(&mut self, window: u32, width: u16, height: u16) {
        if window == self.window {
            (self.width, self.height) = (width, height);
        } else if let Some((sec, w, h)) = &mut self.secondary
            && *sec == window
        {
            (*w, *h) = (width, height);
        }
    }

    fn on_expose(&mut self, window: u32) -> Result<()> {
        if window == self.window {
            self.draw()?;
            if let Some(kind) = self.secondary_kind.take() {
                self.open_secondary(&kind)?;
            }
            return Ok(());
        }
        if let Some((sec, w, h)) = self.secondary
            && sec == window
        {
            self.draw_secondary(sec, w, h)?;
        }
        Ok(())
    }

    fn open_secondary(&mut self, kind: &str) -> Result<()> {
        let type_atom_name = match kind {
            "utility" => b"_NET_WM_WINDOW_TYPE_UTILITY".as_slice(),
            "menu" => b"_NET_WM_WINDOW_TYPE_POPUP_MENU".as_slice(),
            "dialog" => b"_NET_WM_WINDOW_TYPE_DIALOG".as_slice(),
            other => anyhow::bail!("unknown --x11-secondary kind {other:?}"),
        };
        let window_type = self
            .connection
            .intern_atom(false, b"_NET_WM_WINDOW_TYPE")?
            .reply()?
            .atom;
        let kind_atom = self
            .connection
            .intern_atom(false, type_atom_name)?
            .reply()?
            .atom;
        let sec = self.connection.generate_id()?;
        let aux = CreateWindowAux::new()
            .background_pixel(self.white_pixel)
            .override_redirect(u32::from(kind == "menu"))
            .event_mask(EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY);
        self.connection.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            sec,
            self.root,
            0,
            0,
            54,
            120,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &aux,
        )?;
        self.connection.change_property8(
            PropMode::REPLACE,
            sec,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            b"secondary",
        )?;
        self.connection.change_property32(
            PropMode::REPLACE,
            sec,
            window_type,
            AtomEnum::ATOM,
            &[kind_atom],
        )?;
        self.connection.change_property32(
            PropMode::REPLACE,
            sec,
            AtomEnum::WM_TRANSIENT_FOR,
            AtomEnum::WINDOW,
            &[self.window],
        )?;
        self.connection.map_window(sec)?;
        self.connection.flush()?;
        self.secondary = Some((sec, 54, 120));
        Ok(())
    }

    fn draw_secondary(&self, window: u32, w: u16, h: u16) -> Result<()> {
        let aux = ChangeGCAux::new().foreground(pixel([255, 255, 255, 255]));
        self.connection.change_gc(self.gc, &aux)?;
        let rect = Rectangle {
            x: 0,
            y: 0,
            width: w,
            height: h,
        };
        self.connection
            .poly_fill_rectangle(window, self.gc, &[rect])?;
        self.connection.flush()?;
        emit(&ClientEvent::Drew {
            width: w.into(),
            height: h.into(),
        });
        Ok(())
    }

    fn key_event(&self, keycode: u8, state: KeyButMask, pressed: bool) -> ClientEvent {
        let keysym = self
            .keymap
            .keysym(keycode, state.contains(KeyButMask::SHIFT));
        ClientEvent::Key {
            raw_code: u32::from(keycode).saturating_sub(8),
            keysym,
            utf8: pressed.then(|| keysym_text(keysym)).flatten(),
            pressed,
        }
    }
}

fn report_button(button: u8, pressed: bool, x: i16, y: i16) {
    // X11 reports wheel steps as buttons 4-7, pressed then released.
    let step = |dx: i32, dy: i32| ClientEvent::Axis {
        dx: f64::from(dx),
        dy: f64::from(dy),
        dx_v120: dx * 120,
        dy_v120: dy * 120,
    };
    let event = match button {
        1 => button_event(BTN_LEFT, pressed, x, y),
        2 => button_event(BTN_MIDDLE, pressed, x, y),
        3 => button_event(BTN_RIGHT, pressed, x, y),
        4 if pressed => step(0, -1),
        5 if pressed => step(0, 1),
        6 if pressed => step(-1, 0),
        7 if pressed => step(1, 0),
        _ => return,
    };
    emit(&event);
}

fn button_event(code: u32, pressed: bool, x: i16, y: i16) -> ClientEvent {
    ClientEvent::Button {
        code,
        pressed,
        x: x.into(),
        y: y.into(),
    }
}

fn modifiers_event(state: KeyButMask) -> ClientEvent {
    ClientEvent::Modifiers {
        ctrl: state.contains(KeyButMask::CONTROL),
        shift: state.contains(KeyButMask::SHIFT),
        alt: state.contains(KeyButMask::MOD1),
        logo: state.contains(KeyButMask::MOD4),
    }
}

/// The text a keysym types, the way Xlib's `XLookupString` maps it; `None` for keys such as
/// Shift or Return.
fn keysym_text(keysym: u32) -> Option<String> {
    let text = Keysym::new(keysym).key_char()?;
    (!text.is_control()).then(|| String::from(text))
}

/// The 24-bit `TrueColor` pixel value Xwayland uses for an RGBA color.
fn pixel([r, g, b, _]: [u8; 4]) -> u32 {
    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}
