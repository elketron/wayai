//! Replaying a recording as a regression test: the recorded actions run again in order, and
//! every screenshot the agent took is compared with the cursor-free checkpoint saved then.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, SystemTime};

use rmcp::model::CallToolResult;
use serde_json::Value;
use wayai_core::{CommandSink, GoldenName, RecordingName, visual_diff};
use wayai_record::{Timeline, TimelineEvent};

use crate::assertion::{self, Expectation, Verdict};
use crate::golden::Golden;
use crate::server::WayaiServer;
use crate::tool_result::ToolResult;
use crate::{image, wait};

/// After these tools, the replay waits for the screen to settle before going on, instead of
/// copying the agent's own pauses.
const PACED: [&str; 15] = [
    "launch",
    "set_resolution",
    "click",
    "double_click",
    "drag",
    "scroll",
    "move",
    "type_text",
    "key",
    "switch_to",
    "restart",
    "tap",
    "swipe",
    "pinch",
    "click_text",
];
const SETTLE_QUIET: Duration = Duration::from_millis(300);
const SETTLE_MIN_PIXELS: u64 = 50;
const SETTLE_TIMEOUT: Duration = Duration::from_secs(5);

pub struct ReplayOptions {
    /// How long a recorded screenshot may take to match again.
    pub checkpoint_timeout: Duration,
    pub tolerance: u8,
}

#[derive(Default)]
pub struct ReplayReport {
    /// Recorded actions run again.
    pub actions: usize,
    /// Screenshot checkpoints and assertions compared.
    pub checks: usize,
    /// Recorded calls a replay does not repeat (rejected actions, lists, logs, annotations).
    pub skipped: usize,
    pub failures: Vec<ReplayFailure>,
    /// Caveats about the recording itself.
    pub notes: Vec<String>,
}

pub struct ReplayFailure {
    /// 1-based position in the recording's timeline.
    pub step: usize,
    pub t_ms: u64,
    pub tool: String,
    pub message: String,
    /// A base64 PNG showing the difference, when there is one.
    pub image: Option<String>,
}

/// One recorded tool call, as the replay sees it.
struct Step<'a> {
    number: usize,
    t_ms: u64,
    tool: &'a str,
    args: &'a Value,
    ok: bool,
    result: &'a str,
}

/// Replays `timeline` (the recording `name` under `root`) through `server`.
pub async fn run(
    server: &WayaiServer,
    sink: &dyn CommandSink,
    root: &Path,
    name: &RecordingName,
    timeline: &Timeline,
    options: &ReplayOptions,
) -> ReplayReport {
    let mut report = ReplayReport::default();
    if !timeline.meta.apps_at_start.is_empty() {
        report.notes.push(format!(
            "The recording started with apps already running ({}); the replay starts \
             without them.",
            timeline.meta.apps_at_start.join(", ")
        ));
    }
    if timeline
        .events
        .iter()
        .any(|event| matches!(event, TimelineEvent::PersonDrove { .. }))
    {
        report.notes.push(
            "A person drove the app from the viewer during this recording; their input is not \
             recorded, so the replay cannot repeat it and later checks may fail."
                .to_owned(),
        );
    }
    // Recorded app ids, mapped to the ids the same launches get now.
    let mut ids: HashMap<u64, u64> = HashMap::new();
    for (index, event) in timeline.events.iter().enumerate() {
        let TimelineEvent::ToolCall {
            t_ms,
            tool,
            args,
            ok,
            result,
            checkpoint,
            ..
        } = event
        else {
            continue;
        };
        let step = Step {
            number: index + 1,
            t_ms: *t_ms,
            tool,
            args,
            ok: *ok,
            result,
        };
        match checkpoint {
            Some(path) => {
                check_checkpoint(sink, root, name, path, &step, options, &mut report).await;
            }
            None if *ok && tool == "screenshot" => {
                report.checks += 1;
                report.failures.push(ReplayFailure {
                    step: step.number,
                    t_ms: *t_ms,
                    tool: tool.clone(),
                    message: "Recorded screenshot has no checkpoint; record it again".to_owned(),
                    image: None,
                });
            }
            None => repeat(server, sink, &step, &mut ids, &mut report).await,
        }
    }
    report
}

/// Runs a recorded call again, keeping app ids in step with the recording.
async fn repeat(
    server: &WayaiServer,
    sink: &dyn CommandSink,
    step: &Step<'_>,
    ids: &mut HashMap<u64, u64>,
    report: &mut ReplayReport,
) {
    // Rejected mutations (e.g. a click blocked by Drive) never happened.
    // Assertions always describe an expectation, even if it originally failed.
    if !step.ok && step.tool != "assert_screen" {
        report.skipped += 1;
        return;
    }
    let args = match remap_ids(step, ids) {
        Ok(args) => args,
        Err(message) => {
            report.skipped += 1;
            report.failures.push(ReplayFailure {
                step: step.number,
                t_ms: step.t_ms,
                tool: step.tool.to_owned(),
                message,
                image: None,
            });
            return;
        }
    };
    let Some(outcome) = server.replay_step(step.tool, args).await else {
        report.skipped += 1;
        return;
    };
    let (ok, text, image) = summarize(&outcome);
    if step.tool == "assert_screen" {
        report.checks += 1;
    } else {
        report.actions += 1;
    }
    if ok
        && step.tool == "launch"
        && let (Some(recorded), Some(now)) = (app_id(step.result), app_id(&text))
    {
        ids.insert(recorded, now);
    }
    if !ok {
        report.failures.push(ReplayFailure {
            step: step.number,
            t_ms: step.t_ms,
            tool: step.tool.to_owned(),
            message: if step.ok {
                format!("succeeded when recorded, fails now: {text}")
            } else {
                text
            },
            image,
        });
    }
    if PACED.contains(&step.tool) {
        // A screen that never settles is reported by the checkpoints that follow.
        let _ = wait::until_settled(sink, SETTLE_QUIET, SETTLE_MIN_PIXELS, SETTLE_TIMEOUT).await;
    }
}

/// Compares the screen with the checkpoint saved when the agent took this screenshot.
async fn check_checkpoint(
    sink: &dyn CommandSink,
    root: &Path,
    name: &RecordingName,
    path: &str,
    step: &Step<'_>,
    options: &ReplayOptions,
    report: &mut ReplayReport,
) {
    report.checks += 1;
    let fail = |message: String, image: Option<String>| ReplayFailure {
        step: step.number,
        t_ms: step.t_ms,
        tool: step.tool.to_owned(),
        message,
        image,
    };
    let golden = match load_checkpoint(root, name, path) {
        Ok(golden) => golden,
        Err(err) => return report.failures.push(fail(err, None)),
    };
    let expected = Expectation {
        golden: &golden,
        tolerance: options.tolerance,
        max_differing: 0,
        ignore: &[],
        timeout: options.checkpoint_timeout,
    };
    match assertion::check(sink, &expected).await {
        Ok(Verdict::Match { .. }) => {}
        Ok(Verdict::WrongScreen { actual }) => report.failures.push(fail(
            format!(
                "the screen is {actual}, the recording's was {}",
                golden.screen
            ),
            None,
        )),
        Ok(Verdict::Mismatch { diff, current }) => {
            let picture = visual_diff::diff_image(&golden.image, &current, &diff);
            let place = diff
                .bounds
                .map_or_else(String::new, |b| format!(" within {b}"));
            report.failures.push(fail(
                format!(
                    "the screen differs from the recorded screenshot: {} of {} pixels{place}",
                    diff.differing, diff.compared
                ),
                image::png_base64(&picture).ok(),
            ));
        }
        Err(err) => report.failures.push(fail(err, None)),
    }
}

fn load_checkpoint(root: &Path, name: &RecordingName, path: &str) -> Result<Golden, String> {
    let png = wayai_record::checkpoint(root, name, path).map_err(|err| err.to_string())?;
    let image = image::decode_png(&png)?;
    Ok(Golden {
        name: GoldenName::new("checkpoint").map_err(|err| err.to_string())?,
        screen: image.resolution(),
        image,
        region: None,
        saved_at: SystemTime::now(),
    })
}

/// Recorded ids are local to the original session. Never use one directly: it
/// could name a different app (including an exited app that `restart` can revive).
fn remap_ids(step: &Step<'_>, ids: &HashMap<u64, u64>) -> Result<Value, String> {
    let mut args = step.args.clone();
    let (key, id) = match step.tool {
        "kill" | "restart" | "switch_to" => ("id", args.get("id").and_then(Value::as_u64)),
        // When the caller omitted `app`, the result identifies the resized app.
        "set_resolution" if args.is_object() => (
            "app",
            args.get("app")
                .and_then(Value::as_u64)
                .or_else(|| app_id(step.result)),
        ),
        _ => return Ok(args),
    };
    let id = id.ok_or_else(|| "missing app id in recording; record the action again".to_owned())?;
    let now = ids.get(&id).ok_or_else(|| {
        format!("no replayed launch for recorded app {id}; start recording before launching it")
    })?;
    args[key] = Value::from(*now);
    Ok(args)
}

/// The `id` in an app result. `AppView` writes it first, so even results
/// shortened in the middle of a long command line retain the mapping.
fn app_id(output: &str) -> Option<u64> {
    let json = &output[output.find('{')?..];
    if output.ends_with('…')
        && let Some((first, _)) = json.split_once(',')
        && let Ok(info) = serde_json::from_str::<Value>(&format!("{first}}}"))
        && let Some(id) = info.get("id").and_then(Value::as_u64)
    {
        return Some(id);
    }
    let info: Value = serde_json::Deserializer::from_str(json)
        .into_iter()
        .next()?
        .ok()?;
    info.get("id")?.as_u64()
}

/// Whether a tool call succeeded, its text, and its first image.
fn summarize(outcome: &ToolResult) -> (bool, String, Option<String>) {
    let Ok(result): &Result<CallToolResult, _> = outcome else {
        return (false, "internal error".to_owned(), None);
    };
    let text: Vec<&str> = result
        .content
        .iter()
        .filter_map(|block| block.as_text())
        .map(|text| text.text.as_str())
        .collect();
    let image = result
        .content
        .iter()
        .find_map(|block| block.as_image())
        .map(|image| image.data.clone());
    (result.is_error != Some(true), text.join("\n"), image)
}
