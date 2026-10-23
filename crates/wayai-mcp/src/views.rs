//! What the tools report back, shaped for an LLM reader.

use serde::Serialize;
use wayai_core::{AppInfo, AppLogs, AppStatus};

#[derive(Debug, Serialize)]
pub struct AppView {
    pub id: u32,
    pub command: String,
    pub pid: u32,
    /// "running", "exited with code N" or "killed by signal N".
    pub status: String,
    /// Screen size while this app is visible, as `WIDTHxHEIGHT`.
    pub resolution: String,
    pub visible: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Window size as `WIDTHxHEIGHT`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_size: Option<String>,
}

pub fn app_view(info: &AppInfo) -> AppView {
    AppView {
        id: info.id.get(),
        command: info.command.clone(),
        pid: info.pid,
        status: status_text(info.status),
        resolution: info.resolution.to_string(),
        visible: info.visible,
        title: info.title.clone(),
        window_size: info.size.map(|(w, h)| format!("{w}x{h}")),
    }
}

pub fn status_text(status: AppStatus) -> String {
    match status {
        AppStatus::Running => "running".to_owned(),
        AppStatus::Exited {
            code: Some(code), ..
        } => format!("exited with code {code}"),
        AppStatus::Exited {
            signal: Some(signal),
            ..
        } => format!("killed by signal {signal}"),
        AppStatus::Exited { .. } => "exited".to_owned(),
    }
}

pub fn logs_text(logs: &AppLogs, lines: usize) -> String {
    let truncated = if logs.truncated {
        "\n(older output was dropped; wayai keeps the last 1 MiB per stream)"
    } else {
        ""
    };
    format!(
        "app {id}: {status}{truncated}\n\
         --- stdout (last {lines} lines) ---\n{stdout}\n\
         --- stderr (last {lines} lines) ---\n{stderr}",
        id = logs.id,
        status = status_text(logs.status),
        stdout = logs.stdout,
        stderr = logs.stderr,
    )
}
