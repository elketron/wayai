//! What the tools report back, shaped for an LLM reader.

use std::time::{Duration, SystemTime};

use wayai_core::{Region, ScreenPoint};
use wayai_find::{Element, Found, MatchKind, Source};

use serde::Serialize;
use wayai_core::{AgentReply, Annotation, AppInfo, AppLogs, AppStatus, FrameStats, StoredBatch};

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
pub struct FrameStatsView {
    pub app: u32,
    pub uptime_ms: u128,
    /// From launch to the first frame; absent while the app has not drawn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_to_first_frame_ms: Option<u128>,
    pub total_frames: u64,
    /// The figures below cover the last `window_ms`.
    pub window_ms: u128,
    pub frames_in_window: usize,
    /// Low for an app that is idle, which is normal.
    pub fps: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub median_frame_interval_ms: Option<u128>,
    /// Frames much later than usual while drawing continuously; pauses over 1 s are idle.
    pub janky_frames: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longest_stall_ms: Option<u128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_frame_ms_ago: Option<u128>,
}

pub fn frame_stats_view(stats: &FrameStats) -> FrameStatsView {
    let ms = |duration: Duration| duration.as_millis();
    FrameStatsView {
        app: stats.app.get(),
        uptime_ms: ms(stats.uptime),
        time_to_first_frame_ms: stats.time_to_first_frame.map(ms),
        total_frames: stats.total_frames,
        window_ms: ms(stats.window),
        frames_in_window: stats.frames_in_window,
        fps: (stats.fps * 10.0).round() / 10.0,
        median_frame_interval_ms: stats.median_interval.map(ms),
        janky_frames: stats.janky_frames,
        longest_stall_ms: stats.longest_stall.map(ms),
        last_frame_ms_ago: stats.since_last_frame.map(ms),
    }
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
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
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
        Annotation::Box { region, text } => {
            let (x, y, width, height) = rect(*region);
            AnnotationView::Box {
                text: text.clone(),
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

#[derive(Debug, Serialize)]
pub struct FoundView {
    /// Number to pass to `click_text` as index.
    pub index: usize,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// "accessibility" or "ocr".
    pub source: &'static str,
    /// The whole text matches, not just part of it.
    pub exact: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub in_popup: bool,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Where `click_text` clicks.
    pub center: [u32; 2],
}

pub fn found_view(index: usize, found: &Found) -> FoundView {
    let element = &found.element;
    let (origin, size) = (element.region.origin(), element.region.size());
    let center = center(element.region);
    FoundView {
        index,
        text: element.text.clone(),
        role: element.role.clone(),
        source: source_name(element.source),
        exact: found.kind == MatchKind::Exact,
        in_popup: element.in_popup,
        x: origin.x(),
        y: origin.y(),
        width: size.width(),
        height: size.height(),
        center: [center.x(), center.y()],
    }
}

/// One match as a line of text, e.g. `2. menu item "New" at 218x29 at (4, 33)`.
pub fn found_line(index: usize, found: &Found) -> String {
    format!(
        "{index}. {} at {}",
        describe(&found.element),
        found.element.region
    )
}

/// What an element is, e.g. `menu item "New" (in a menu)` or `text "Save" (OCR)`.
pub fn describe(element: &Element) -> String {
    let kind = element.role.as_deref().unwrap_or("text");
    let context = match (element.source, element.in_popup) {
        (Source::Ocr, _) => " (OCR)",
        (Source::Accessibility, true) => " (in a menu)",
        (Source::Accessibility, false) => "",
    };
    format!("{kind} {:?}{context}", element.text)
}

/// The middle of a region: where clicking it lands.
pub fn center(region: Region) -> ScreenPoint {
    let (origin, size) = (region.origin(), region.size());
    ScreenPoint::new(
        origin.x() + size.width() / 2,
        origin.y() + size.height() / 2,
    )
}

pub fn source_name(source: Source) -> &'static str {
    match source {
        Source::Accessibility => "accessibility",
        Source::Ocr => "ocr",
    }
}
