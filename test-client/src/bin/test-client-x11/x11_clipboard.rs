use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use test_client::clipboard::ClipboardTask;
use test_client::event::{ClientEvent, emit};
use x11rb::CURRENT_TIME;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt, EventMask, PropMode, SELECTION_NOTIFY_EVENT,
    SelectionNotifyEvent, SelectionRequestEvent,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// How often a paste is retried while the clipboard has no owner yet.
const PASTE_ATTEMPTS: u32 = 100;
const PASTE_RETRY: Duration = Duration::from_millis(50);

/// The X11 side of `--copy` and `--paste`: owns `CLIPBOARD` and answers requests for it, or
/// converts it into a property on our window and reads that.
pub struct X11Clipboard {
    task: ClipboardTask,
    clipboard: Atom,
    targets: Atom,
    utf8: Atom,
    /// Where pasted text is delivered on our window.
    paste_property: Atom,
    paste_attempts: u32,
}

impl X11Clipboard {
    pub fn new(connection: &RustConnection, task: ClipboardTask) -> Result<Self> {
        let atom = |name: &str| -> Result<Atom> {
            Ok(connection
                .intern_atom(false, name.as_bytes())?
                .reply()?
                .atom)
        };
        Ok(Self {
            task,
            clipboard: atom("CLIPBOARD")?,
            targets: atom("TARGETS")?,
            utf8: atom("UTF8_STRING")?,
            paste_property: atom("WAYAI_PASTE")?,
            paste_attempts: 0,
        })
    }

    /// Starts the task once the window exists: takes the clipboard, or asks for its text.
    pub fn start(&mut self, connection: &RustConnection, window: u32) -> Result<()> {
        match self.task {
            ClipboardTask::None => Ok(()),
            ClipboardTask::Copy(_) => self.take_ownership(connection, window),
            ClipboardTask::Paste => self.request_paste(connection, window),
        }
    }

    fn take_ownership(&self, connection: &RustConnection, window: u32) -> Result<()> {
        connection.set_selection_owner(window, self.clipboard, CURRENT_TIME)?;
        let owner = connection
            .get_selection_owner(self.clipboard)?
            .reply()?
            .owner;
        if owner != window {
            anyhow::bail!("could not take the clipboard");
        }
        emit(&ClientEvent::Copied);
        Ok(())
    }

    fn request_paste(&mut self, connection: &RustConnection, window: u32) -> Result<()> {
        self.paste_attempts += 1;
        connection.convert_selection(
            window,
            self.clipboard,
            self.utf8,
            self.paste_property,
            CURRENT_TIME,
        )?;
        connection.flush()?;
        Ok(())
    }

    /// Another client pastes what we copied: answer with the text, or with what we offer.
    pub fn on_request(
        &self,
        connection: &RustConnection,
        request: &SelectionRequestEvent,
    ) -> Result<()> {
        let ClipboardTask::Copy(text) = &self.task else {
            return Ok(());
        };
        let property = if request.target == self.targets {
            let offered = [self.targets, self.utf8];
            connection.change_property32(
                PropMode::REPLACE,
                request.requestor,
                request.property,
                AtomEnum::ATOM,
                &offered,
            )?;
            request.property
        } else {
            // Any other target is a text request: our only data is text.
            connection.change_property8(
                PropMode::REPLACE,
                request.requestor,
                request.property,
                request.target,
                text.as_bytes(),
            )?;
            request.property
        };
        let notify = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property,
        };
        connection.send_event(false, request.requestor, EventMask::NO_EVENT, notify)?;
        connection.flush()?;
        Ok(())
    }

    /// The clipboard's text arrived on our window, or there was none yet.
    pub fn on_notify(
        &mut self,
        connection: &RustConnection,
        window: u32,
        notify: &SelectionNotifyEvent,
    ) -> Result<()> {
        let ClipboardTask::Paste = self.task else {
            return Ok(());
        };
        if notify.property == u32::from(AtomEnum::NONE) {
            if self.paste_attempts >= PASTE_ATTEMPTS {
                anyhow::bail!("the clipboard stayed empty");
            }
            thread::sleep(PASTE_RETRY);
            return self.request_paste(connection, window);
        }
        let reply = connection
            .get_property(
                true,
                window,
                self.paste_property,
                AtomEnum::ANY,
                0,
                u32::MAX,
            )?
            .reply()?;
        let text = String::from_utf8(reply.value).context("the clipboard is not UTF-8")?;
        self.task = ClipboardTask::None;
        emit(&ClientEvent::Pasted { text });
        Ok(())
    }
}
