use std::sync::Arc;
use std::time::Duration;

use crate::{
    AppId, AppInfo, AppLogs, CommandError, DriveControl, DriveSession, FrameStats, InputAction,
    LaunchSpec, PersonInput, RuntimeResolution, Screenshot,
};

/// Where the compositor sends the result of a [`Command`].
pub type Reply<T> = oneshot::Sender<Result<T, CommandError>>;

/// One compositor snapshot. Both views share their pixels when the cursor is hidden.
#[derive(Clone, Debug)]
pub struct ScreenFrame {
    pub app: Option<AppId>,
    pub sequence: u64,
    pub captured_at: std::time::Instant,
    pub clean: Screenshot,
    pub image: Screenshot,
}

/// A request from the MCP side to the compositor. Each variant carries its own reply channel.
#[derive(Debug)]
pub enum Command {
    /// Render the visible app and return the output's pixels.
    Screenshot(Reply<Screenshot>),
    /// Like `Screenshot`, without the agent cursor: for comparing screens, where the
    /// pointer position must not matter.
    CleanScreenshot(Reply<Screenshot>),
    /// Capture pixels, cursor and ownership together on the compositor thread.
    Snapshot {
        cursor: bool,
        reply: Reply<ScreenFrame>,
    },
    /// Inject pointer or keyboard input as the agent. Never touches the host's real devices.
    Input(InputAction, Reply<()>),
    /// Cancel agent gestures and grant the viewer the seat in one compositor turn.
    BeginDrive(Arc<DriveControl>, Reply<Option<DriveSession>>),
    /// Inject one device event from the person driving in the viewer, on the same pointer
    /// and keyboard as the agent's input.
    PersonInput(PersonInput, Reply<()>),
    /// Start an app on top of the stack. Replies once the process is spawned, before it has
    /// necessarily drawn anything.
    Launch(LaunchSpec, Reply<AppInfo>),
    /// Running apps, oldest launch first. Exited apps are left out but stay reachable by id
    /// for `Logs` and `Restart` until they are among the oldest exits.
    ListApps(Reply<Vec<AppInfo>>),
    /// The last `lines` lines of an app's stdout and stderr (everything kept if `None`).
    Logs {
        id: AppId,
        lines: Option<usize>,
        reply: Reply<AppLogs>,
    },
    /// Bring a running app's windows to the top of the stack, making it visible.
    SwitchTo(AppId, Reply<AppInfo>),
    /// Stop an app and its child processes. Replies once it has exited.
    Kill(AppId, Reply<AppInfo>),
    /// Stop an app if it is running, then start it again with the same id and spec.
    Restart(AppId, Reply<AppInfo>),
    /// Give a running app a new resolution: the given one, or the one the screen shows now
    /// if `None`. Its windows are configured to the new size, and if it is on screen the
    /// output switches at once.
    SetResolution {
        app: Option<AppId>,
        resolution: RuntimeResolution,
        reply: Reply<AppInfo>,
    },
    /// Apply a viewer resize only if the expected app still owns the screen
    /// and the viewer is still allowed to resize it.
    Fit {
        app: AppId,
        resolution: RuntimeResolution,
        control: Arc<DriveControl>,
        driving: bool,
        reply: Reply<Option<AppInfo>>,
    },
    /// How an app has been drawing: the given one, or the visible one if `None`.
    FrameStats(Option<AppId>, Reply<FrameStats>),
    /// How long the screen has gone without a change: no frame from the visible app that
    /// damaged at least `min_pixels`, and no other app becoming visible.
    QuietFor {
        min_pixels: u64,
        reply: Reply<Duration>,
    },
}
