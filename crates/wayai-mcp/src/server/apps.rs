use crate::params::{Action, AppIdParams, LaunchParams, LogsParams, SetResolutionParams};
use crate::tool_result::{ToolResult, failure, json, text};
use crate::{Shared, views};
use std::path::PathBuf;
use wayai_core::{
    AppId, Command, CommandError, LaunchSpec, Resolution, RuntimeResolution, request,
};

/// Default number of log lines per stream.
const DEFAULT_LOG_LINES: usize = 200;

pub(super) async fn launch(shared: &Shared, action: Action<LaunchParams>) -> ToolResult {
    let params = action.params;
    let resolution = match params
        .resolution
        .map(|r| r.parse::<Resolution>())
        .transpose()
    {
        Ok(resolution) => resolution,
        Err(err) => return failure(err),
    };
    let spec = LaunchSpec {
        command: params.command,
        args: params.args,
        env: params.env.into_iter().collect(),
        cwd: params.cwd.map(PathBuf::from),
        resolution,
        background: params.background,
    };
    let info = request(shared.sink.as_ref(), |reply| Command::Launch(spec, reply)).await;
    action.screenshot_ms.finish(shared, app_result(info)).await
}

pub(super) async fn list_apps(shared: &Shared, (): ()) -> ToolResult {
    match request(shared.sink.as_ref(), Command::ListApps).await {
        Ok(apps) => json(&apps.iter().map(views::app_view).collect::<Vec<_>>()),
        Err(err) => failure(err),
    }
}

pub(super) async fn logs(shared: &Shared, params: LogsParams) -> ToolResult {
    let id = AppId::new(params.id);
    let lines = params.lines.unwrap_or(DEFAULT_LOG_LINES);
    let logs = request(shared.sink.as_ref(), |reply| Command::Logs {
        id,
        lines: Some(lines),
        reply,
    })
    .await;
    match logs {
        Ok(logs) => text(views::logs_text(&logs, lines)),
        Err(err) => failure(err),
    }
}

pub(super) async fn switch_to(shared: &Shared, action: Action<AppIdParams>) -> ToolResult {
    let id = AppId::new(action.params.id);
    let info = request(shared.sink.as_ref(), |reply| Command::SwitchTo(id, reply)).await;
    action.screenshot_ms.finish(shared, app_result(info)).await
}

pub(super) async fn set_resolution(
    shared: &Shared,
    action: Action<SetResolutionParams>,
) -> ToolResult {
    let params = action.params;
    let resolution = match params.resolution.parse::<RuntimeResolution>() {
        Ok(resolution) => resolution,
        Err(err) => return failure(err),
    };
    let app = params.app.map(AppId::new);
    let result = app_result(
        request(shared.sink.as_ref(), |reply| Command::SetResolution {
            app,
            resolution,
            reply,
        })
        .await,
    );
    action.screenshot_ms.finish(shared, result).await
}

pub(super) async fn kill(shared: &Shared, action: Action<AppIdParams>) -> ToolResult {
    let id = AppId::new(action.params.id);
    let info = request(shared.sink.as_ref(), |reply| Command::Kill(id, reply)).await;
    action.screenshot_ms.finish(shared, app_result(info)).await
}

pub(super) async fn restart(shared: &Shared, action: Action<AppIdParams>) -> ToolResult {
    let id = AppId::new(action.params.id);
    let info = request(shared.sink.as_ref(), |reply| Command::Restart(id, reply)).await;
    action.screenshot_ms.finish(shared, app_result(info)).await
}

fn app_result(info: Result<wayai_core::AppInfo, CommandError>) -> ToolResult {
    match info {
        Ok(info) => json(&views::app_view(&info)),
        Err(err) => failure(err),
    }
}
