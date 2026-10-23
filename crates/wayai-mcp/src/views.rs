//! What the tools report back, shaped for an LLM reader.

use std::time::SystemTime;

use serde::Serialize;
use wayai_core::{AgentReply, Annotation, AppInfo, AppLogs, AppStatus, StoredBatch};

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

#[derive(Debug, Serialize)]
pub struct BatchView {
    pub batch: u32,
    pub seconds_ago: u64,
    /// The app that was visible when the user sent the batch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<u32>,
    /// Size of the frame the user drew on; coordinates are pixels of that frame.
    pub frame: String,
    pub annotations: Vec<AnnotationView>,
    /// You marked it done with `reply_annotation`.
    pub resolved: bool,
    /// What you already answered, oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub your_replies: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnnotationView {
    Pen {
        points: Vec<[u32; 2]>,
    },
    Arrow {
        from: [u32; 2],
        to: [u32; 2],
    },
    Box {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    Highlight {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    Comment {
        x: u32,
        y: u32,
        text: String,
    },
}

pub fn batch_view(stored: &StoredBatch) -> BatchView {
    let batch = &stored.batch;
    let seconds_ago = SystemTime::now()
        .duration_since(batch.sent_at)
        .map_or(0, |age| age.as_secs());
    BatchView {
        batch: batch.id,
        seconds_ago,
        app: batch.app.map(wayai_core::AppId::get),
        frame: batch.frame.resolution().to_string(),
        annotations: batch.annotations.iter().map(annotation_view).collect(),
        resolved: stored.resolved,
        your_replies: stored
            .replies
            .iter()
            .map(|reply: &AgentReply| reply.text.clone())
            .collect(),
    }
}

fn annotation_view(annotation: &Annotation) -> AnnotationView {
    let xy = |p: wayai_core::ScreenPoint| [p.x(), p.y()];
    match annotation {
        Annotation::Pen { points } => AnnotationView::Pen {
            points: points.iter().copied().map(xy).collect(),
        },
        Annotation::Arrow { from, to } => AnnotationView::Arrow {
            from: xy(*from),
            to: xy(*to),
        },
        Annotation::Box { region } => {
            let (x, y, width, height) = rect(*region);
            AnnotationView::Box {
                x,
                y,
                width,
                height,
            }
        }
        Annotation::Highlight { region } => {
            let (x, y, width, height) = rect(*region);
            AnnotationView::Highlight {
                x,
                y,
                width,
                height,
            }
        }
        Annotation::Comment { at, text } => AnnotationView::Comment {
            x: at.x(),
            y: at.y(),
            text: text.clone(),
        },
    }
}

fn rect(region: wayai_core::Region) -> (u32, u32, u32, u32) {
    let origin = region.origin();
    let size = region.size();
    (origin.x(), origin.y(), size.width(), size.height())
}
