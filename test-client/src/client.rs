use std::io::{Read, Write};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result};
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, FrameCallbackData};
use smithay_client_toolkit::data_device_manager::data_device::{DataDevice, DataDeviceHandler};
use smithay_client_toolkit::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use smithay_client_toolkit::data_device_manager::data_source::{
    CopyPasteSource, DataSourceHandler,
};
use smithay_client_toolkit::data_device_manager::{DataDeviceManagerState, WritePipe};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::client::globals::GlobalList;
use smithay_client_toolkit::reexports::client::protocol::wl_data_device::WlDataDevice;
use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;
use smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface, wl_touch,
};
use smithay_client_toolkit::reexports::client::{Connection, QueueHandle};
use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_positioner::{
    Anchor, Gravity,
};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::keyboard::{
    KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers,
};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::touch::TouchHandler;
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::xdg::popup::{Popup, PopupConfigure, PopupHandler};
use smithay_client_toolkit::shell::xdg::window::{
    Window, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shell::xdg::{XdgPositioner, XdgShell, XdgSurface};
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{delegate_registry, registry_handlers};
use test_client::clipboard::{ClipboardTask, TEXT_MIMES};
use test_client::event::{ClientEvent, emit};
use test_client::options::{Animation, Options};
use test_client::pattern;

/// Linux `BTN_RIGHT`: a right click opens the popup.
const BTN_RIGHT: u32 = 0x111;
/// Size used when the compositor leaves the choice to us.
const FALLBACK_SIDE: u32 = 256;

pub struct TestClient {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    touch: Option<wl_touch::WlTouch>,
    shm: Shm,
    pool: SlotPool,
    compositor: CompositorState,
    xdg_shell: XdgShell,
    window: Window,
    seat: Option<wl_seat::WlSeat>,
    data_devices: DataDeviceManagerState,
    data_device: Option<DataDevice>,
    clipboard: ClipboardTask,
    /// `--animate`: frames still to draw after the first, and the square's last position.
    animation: Option<Animation>,
    animated: u32,
    square: Option<(i32, i32)>,
    size: (u32, u32),
    /// The window size for the accessibility tree (`--a11y`), which reads it from another
    /// thread.
    shared_size: Arc<Mutex<(u32, u32)>>,
    /// The clipboard source while this client owns the clipboard.
    copied: Option<CopyPasteSource>,
    /// Opened on a right click, with a grab; at most one at a time.
    popup: Option<Popup>,
    /// Whether the popup has keyboard focus, so Escape closes it like in real toolkits.
    popup_focused: bool,
    exit: bool,
}

impl TestClient {
    pub fn new(globals: &GlobalList, qh: &QueueHandle<Self>, options: Options) -> Result<Self> {
        let compositor = CompositorState::bind(globals, qh).context("wl_compositor missing")?;
        let xdg_shell = XdgShell::bind(globals, qh).context("xdg_wm_base missing")?;
        let shm = Shm::bind(globals, qh).context("wl_shm missing")?;
        let pool = SlotPool::new(256 * 256 * 4, &shm).context("create shm pool")?;
        let data_devices =
            DataDeviceManagerState::bind(globals, qh).context("wl_data_device_manager missing")?;

        // Like real toolkits, set up the clipboard before the window maps: a data device
        // created after the client got focus only sees the next clipboard change.
        let seat_state = SeatState::new(globals, qh);
        let seat = seat_state.seats().next();
        let data_device = seat
            .as_ref()
            .map(|seat| data_devices.get_data_device(qh, seat));

        let surface = compositor.create_surface(qh);
        let window = xdg_shell.create_window(surface, WindowDecorations::ServerDefault, qh);
        window.set_title("wayai test-client");
        window.set_app_id("wayai.test-client");
        // The initial commit without a buffer asks the compositor for a configure.
        window.commit();

        Ok(Self {
            registry_state: RegistryState::new(globals),
            output_state: OutputState::new(globals, qh),
            seat_state,
            pointer: None,
            keyboard: None,
            touch: None,
            shm,
            pool,
            compositor,
            xdg_shell,
            window,
            seat,
            data_devices,
            data_device,
            clipboard: options.clipboard,
            animation: options.animation,
            animated: 0,
            square: None,
            size: (FALLBACK_SIDE, FALLBACK_SIDE),
            shared_size: Arc::new(Mutex::new((FALLBACK_SIDE, FALLBACK_SIDE))),
            copied: None,
            popup: None,
            popup_focused: false,
            exit: false,
        })
    }

    pub fn size_handle(&self) -> Arc<Mutex<(u32, u32)>> {
        Arc::clone(&self.shared_size)
    }

    pub fn should_exit(&self) -> bool {
        self.exit
    }

    /// Opens the popup with its top-left corner at `(x, y)` in the window, grabbing input
    /// with the serial of the click that opened it.
    fn open_popup(&mut self, qh: &QueueHandle<Self>, x: f64, y: f64, serial: u32) -> Result<()> {
        let (width, height) = pattern::POPUP_SIZE;
        let positioner = XdgPositioner::new(&self.xdg_shell).context("create positioner")?;
        positioner.set_size(i32::try_from(width)?, i32::try_from(height)?);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "pointer positions are small"
        )]
        positioner.set_anchor_rect(x as i32, y as i32, 1, 1);
        positioner.set_anchor(Anchor::TopLeft);
        positioner.set_gravity(Gravity::BottomRight);
        let popup = Popup::new(
            self.window.xdg_surface(),
            &positioner,
            qh,
            &self.compositor,
            &self.xdg_shell,
        )
        .context("create popup")?;
        if let Some(seat) = &self.seat {
            popup.xdg_popup().grab(seat, serial);
        }
        // The initial commit without a buffer asks the compositor for a configure.
        popup.wl_surface().commit();
        self.popup = Some(popup);
        Ok(())
    }

    /// Copies the `--copy` text, with the serial of the keyboard focus that allows it.
    fn copy_if_asked(&mut self, qh: &QueueHandle<Self>, serial: u32) {
        let (ClipboardTask::Copy(_), Some(device)) = (&self.clipboard, &self.data_device) else {
            return;
        };
        let source = self.data_devices.create_copy_paste_source(qh, TEXT_MIMES);
        source.set_selection(device, serial);
        self.copied = Some(source);
        emit(&ClientEvent::Copied);
    }

    /// Reads the offered clipboard for `--paste`, once.
    fn paste_if_asked(&mut self, conn: &Connection) -> Result<()> {
        let ClipboardTask::Paste = self.clipboard else {
            return Ok(());
        };
        let Some(offer) = self
            .data_device
            .as_ref()
            .and_then(|device| device.data().selection_offer())
        else {
            return Ok(());
        };
        let mime = offer
            .with_mime_types(|offered| {
                TEXT_MIMES
                    .into_iter()
                    .find(|mime| offered.iter().any(|offered| offered == mime))
            })
            .context("the clipboard has no text")?;
        let mut pipe = offer
            .receive(mime.to_owned())
            .context("receive the clipboard")?;
        conn.flush().context("send the receive request")?;
        let mut text = String::new();
        pipe.read_to_string(&mut text)
            .context("read the clipboard")?;
        self.clipboard = ClipboardTask::None;
        emit(&ClientEvent::Pasted { text });
        Ok(())
    }

    fn draw_popup(&mut self) -> Result<()> {
        let Some(popup) = &self.popup else {
            return Ok(());
        };
        let (width, height) = pattern::POPUP_SIZE;
        let (w, h) = (i32::try_from(width)?, i32::try_from(height)?);
        let (buffer, canvas) = self
            .pool
            .create_buffer(w, h, w * 4, wl_shm::Format::Argb8888)
            .context("create popup buffer")?;
        let [red, green, blue, alpha] = pattern::POPUP;
        for pixel in canvas.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[blue, green, red, alpha]);
        }
        popup.wl_surface().damage_buffer(0, 0, w, h);
        buffer
            .attach_to(popup.wl_surface())
            .context("attach popup buffer")?;
        popup.wl_surface().commit();
        emit(&ClientEvent::PopupDrew { width, height });
        Ok(())
    }

    fn draw(&mut self, qh: &QueueHandle<Self>, width: u32, height: u32) -> Result<()> {
        self.size = (width, height);
        *self
            .shared_size
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = (width, height);
        let (w, h) = (i32::try_from(width)?, i32::try_from(height)?);
        self.commit_frame(qh, &[(0, 0, w, h)])?;
        emit(&ClientEvent::Drew { width, height });
        Ok(())
    }

    /// Draws the pattern (with the `--animate` square, if any), damages `damage` as
    /// `(x, y, width, height)` rectangles, and asks for a frame callback while the animation
    /// has frames left.
    fn commit_frame(
        &mut self,
        qh: &QueueHandle<Self>,
        damage: &[(i32, i32, i32, i32)],
    ) -> Result<()> {
        let (width, height) = self.size;
        let w = i32::try_from(width).context("width too large")?;
        let h = i32::try_from(height).context("height too large")?;
        let stride = w.checked_mul(4).context("stride too large")?;
        let (buffer, canvas) = self
            .pool
            .create_buffer(w, h, stride, wl_shm::Format::Argb8888)
            .context("create shm buffer")?;
        pattern::fill_argb8888(canvas, width as usize, height as usize);
        if let (Some((x, y)), Some(animation)) = (self.square, self.animation) {
            fill_square(canvas, width as usize, (x, y), animation.side);
        }

        let surface = self.window.wl_surface();
        for &(x, y, w, h) in damage {
            surface.damage_buffer(x, y, w, h);
        }
        buffer.attach_to(surface).context("attach buffer")?;
        if self
            .animation
            .is_some_and(|animation| self.animated < animation.frames)
        {
            surface.frame(qh, FrameCallbackData(surface.clone()));
        }
        self.window.commit();
        Ok(())
    }

    /// The next `--animate` frame: the square moves right, wrapping at the window's edge.
    fn animate(&mut self, qh: &QueueHandle<Self>) -> Result<()> {
        let Some(animation) = self.animation else {
            return Ok(());
        };
        if self.animated >= animation.frames {
            return Ok(());
        }
        self.animated += 1;
        let side = i32::try_from(animation.side)?;
        let room = i32::try_from(self.size.0)?.saturating_sub(side).max(1);
        let x = (i32::try_from(self.animated)? * 7) % room;
        let previous = self.square.replace((x, 10));
        let mut damage = vec![(x, 10, side, side)];
        damage.extend(previous.map(|(px, py)| (px, py, side, side)));
        self.commit_frame(qh, &damage)?;
        if self.animated == animation.frames {
            emit(&ClientEvent::AnimationDone {
                frames: animation.frames,
            });
        }
        Ok(())
    }
}

/// Paints a black `side`-pixel square at `(x, y)` into an ARGB8888 canvas `width` wide.
fn fill_square(canvas: &mut [u8], width: usize, (x, y): (i32, i32), side: u32) {
    let (x, y, side) = (
        x.unsigned_abs() as usize,
        y.unsigned_abs() as usize,
        side as usize,
    );
    let rows = canvas.chunks_exact_mut(width * 4).skip(y).take(side);
    for row in rows {
        let end = ((x + side) * 4).min(row.len());
        for pixel in row[(x * 4).min(end)..end].chunks_exact_mut(4) {
            pixel.copy_from_slice(&[0, 0, 0, 255]);
        }
    }
}

fn report_pointer_event(event: &PointerEvent) {
    let (x, y) = event.position;
    let reported = match event.kind {
        PointerEventKind::Enter { .. } => ClientEvent::PointerEnter { x, y },
        PointerEventKind::Motion { .. } => ClientEvent::PointerMotion { x, y },
        PointerEventKind::Press { button, .. } => ClientEvent::Button {
            code: button,
            pressed: true,
            x,
            y,
        },
        PointerEventKind::Release { button, .. } => ClientEvent::Button {
            code: button,
            pressed: false,
            x,
            y,
        },
        PointerEventKind::Axis {
            horizontal,
            vertical,
            ..
        } => ClientEvent::Axis {
            dx: horizontal.absolute,
            dy: vertical.absolute,
            dx_v120: horizontal.value120,
            dy_v120: vertical.value120,
        },
        PointerEventKind::Leave { .. } => return,
    };
    emit(&reported);
}

fn key_event(event: &KeyEvent, pressed: bool) -> ClientEvent {
    ClientEvent::Key {
        raw_code: event.raw_code,
        keysym: event.keysym.raw(),
        utf8: event.utf8.clone().filter(|text| !text.is_empty()),
        pressed,
    }
}

impl WindowHandler for TestClient {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let width = configure
            .new_size
            .0
            .map_or(FALLBACK_SIDE, std::num::NonZeroU32::get);
        let height = configure
            .new_size
            .1
            .map_or(FALLBACK_SIDE, std::num::NonZeroU32::get);
        if let Err(err) = self.draw(qh, width, height) {
            tracing::error!(?err, "failed to draw");
            self.exit = true;
        }
    }
}

impl CompositorHandler for TestClient {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        if let Err(err) = self.animate(qh) {
            tracing::error!(?err, "failed to animate");
            self.exit = true;
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for TestClient {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl SeatHandler for TestClient {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        self.seat.get_or_insert(seat);
    }

    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        self.seat.get_or_insert_with(|| seat.clone());
        if self.data_device.is_none() {
            self.data_device = Some(self.data_devices.get_data_device(qh, &seat));
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
        if capability == Capability::Touch && self.touch.is_none() {
            self.touch = self.seat_state.get_touch(qh, &seat).ok();
        }
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        let pointer = (capability == Capability::Pointer).then(|| self.pointer.take());
        if let Some(pointer) = pointer.flatten() {
            pointer.release();
        }
        let keyboard = (capability == Capability::Keyboard).then(|| self.keyboard.take());
        if let Some(keyboard) = keyboard.flatten() {
            keyboard.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for TestClient {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            report_pointer_event(event);
            let PointerEventKind::Press {
                button: BTN_RIGHT,
                serial,
                ..
            } = event.kind
            else {
                continue;
            };
            let (x, y) = event.position;
            if let Err(err) = self.open_popup(qh, x, y, serial) {
                tracing::error!(?err, "failed to open popup");
            }
        }
    }
}

impl TouchHandler for TestClient {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: u32,
        _: wl_surface::WlSurface,
        id: i32,
        (x, y): (f64, f64),
    ) {
        emit(&ClientEvent::TouchDown { id, x, y });
    }

    fn up(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: u32,
        id: i32,
    ) {
        emit(&ClientEvent::TouchUp { id });
    }

    fn motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        id: i32,
        (x, y): (f64, f64),
    ) {
        emit(&ClientEvent::TouchMotion { id, x, y });
    }

    fn shape(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: i32,
        _: f64,
        _: f64,
    ) {
    }

    fn orientation(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: i32,
        _: f64,
    ) {
    }

    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch) {}
}

impl KeyboardHandler for TestClient {
    fn enter(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        serial: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        if self.copied.is_none() {
            self.copy_if_asked(qh, serial);
        }
        let on_popup = self
            .popup
            .as_ref()
            .is_some_and(|popup| popup.wl_surface() == surface);
        self.popup_focused = on_popup;
        emit(if on_popup {
            &ClientEvent::PopupFocused
        } else {
            &ClientEvent::KeyboardEnter
        });
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        emit(&key_event(&event, true));
        if self.popup_focused && event.keysym == Keysym::Escape {
            self.popup = None;
            self.popup_focused = false;
            emit(&ClientEvent::PopupClosed {
                by_compositor: false,
            });
        }
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        emit(&key_event(&event, false));
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        emit(&ClientEvent::Modifiers {
            ctrl: modifiers.ctrl,
            shift: modifiers.shift,
            alt: modifiers.alt,
            logo: modifiers.logo,
        });
    }
}

impl PopupHandler for TestClient {
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Popup, _: PopupConfigure) {
        if let Err(err) = self.draw_popup() {
            tracing::error!(?err, "failed to draw popup");
        }
    }

    fn done(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Popup) {
        self.popup = None;
        self.popup_focused = false;
        emit(&ClientEvent::PopupClosed {
            by_compositor: true,
        });
    }
}

impl DataDeviceHandler for TestClient {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataDevice,
        _: f64,
        _: f64,
        _: &wl_surface::WlSurface,
    ) {
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, _: f64, _: f64) {}

    fn selection(&mut self, conn: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        if let Err(err) = self.paste_if_asked(conn) {
            emit(&ClientEvent::Error {
                message: format!("{err:#}"),
            });
        }
    }

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}
}

impl DataOfferHandler for TestClient {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }

    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
}

impl DataSourceHandler for TestClient {
    fn accept_mime(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: Option<String>,
    ) {
    }

    /// Someone pastes what this client copied.
    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: String,
        mut fd: WritePipe,
    ) {
        let ClipboardTask::Copy(text) = &self.clipboard else {
            return;
        };
        if let Err(err) = fd.write_all(text.as_bytes()) {
            tracing::error!(%err, "failed to send the clipboard");
        }
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {
        self.copied = None;
    }

    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

impl ShmHandler for TestClient {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for TestClient {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![OutputState, SeatState];
}

delegate_registry!(TestClient);
smithay_client_toolkit::delegate_dispatch2!(TestClient);
