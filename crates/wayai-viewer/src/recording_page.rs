//! The recordings list and the player page. The player loads a recording's timeline and plays
//! its frames back like a video, with the agent's tool calls and the person's annotations
//! as markers on the timeline and as a clickable event list.
//!
//! Like the live page, these pages name no URL from the site root, so they work behind any
//! path prefix. The list lives at `<prefix>/view/recordings` and the player at
//! `<prefix>/view/recordings/<name>` (neither has a trailing slash), so from the list
//! `recordings/<name>` is a recording and `../view` the live page; from the player
//! `../recordings` is the list, and its script requests below its own path.

use std::fmt::Write;

use wayai_core::RecordingName;
use wayai_record::RecordingSummary;

const STYLE: &str = r"
  :root { color-scheme: dark; --bar: #1b1b1b; --line: #333; --text: #ccc; --dim: #888;
    --tool: #5b9bd5; --fail: #e64a4a; --shot: #e8e8e8; --note: #f0c040; }
  html, body { margin: 0; background: #111; color: var(--text);
    font: 13px system-ui, sans-serif; }
  a { color: #8fb7cf; }
  header { padding: 8px 14px; display: flex; gap: 14px; align-items: baseline;
    flex-wrap: wrap; background: var(--bar); border-bottom: 1px solid var(--line); }
  header h1 { font-size: 15px; margin: 0; color: #eee; }
  .dim { color: var(--dim); }
";

/// The list of recordings, newest first.
pub fn list_html(recordings: &[RecordingSummary]) -> String {
    let mut rows = String::new();
    for recording in recordings.iter().rev() {
        let duration = recording.duration_ms.map_or_else(
            || "recording…".to_owned(),
            |ms| format!("{}.{} s", ms / 1000, ms % 1000 / 100),
        );
        let _ = write!(
            rows,
            r#"<tr><td><a href="recordings/{name}">{name}</a></td>
<td data-unix="{started}"></td><td>{duration}</td><td>{frames}</td><td>{events}</td></tr>"#,
            name = recording.name,
            started = recording.started_unix,
            frames = recording.frames,
            events = recording.events,
        );
    }
    if recordings.is_empty() {
        rows.push_str(
            r#"<tr><td colspan="5" class="dim">No recordings yet. The agent starts one
with <code>start_recording</code>.</td></tr>"#,
        );
    }
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>wayai recordings</title>
<style>{STYLE}
  main {{ padding: 16px; overflow-x: auto; }}
  table {{ border-collapse: collapse; min-width: 480px; }}
  th, td {{ text-align: left; padding: 6px 14px 6px 0; border-bottom: 1px solid var(--line); }}
  th {{ color: var(--dim); font-weight: 500; }}
</style></head>
<body><header><h1>Recordings</h1><a href="../view">live view</a></header>
<main><table><thead><tr><th>Name</th><th>Started</th><th>Length</th><th>Frames</th>
<th>Events</th></tr></thead><tbody>{rows}</tbody></table></main>
<script>
for (const cell of document.querySelectorAll("[data-unix]")) {{
  cell.textContent = new Date(Number(cell.dataset.unix) * 1000).toLocaleString();
}}
</script></body></html>"#
    )
}

/// The player for one recording; its script loads `timeline` and the frames.
pub fn player_html(name: &RecordingName) -> String {
    PLAYER
        .replace("{STYLE}", STYLE)
        .replace("{NAME}", name.as_str())
}

const PLAYER: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{NAME} · wayai recording</title>
<style>{STYLE}
  body { display: flex; flex-direction: column; height: 100vh; }
  .layout { flex: 1; min-height: 0; display: flex; gap: 12px; padding: 12px; }
  .player { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 8px; }
  .stage { flex: 1; min-height: 0; display: flex; align-items: center; justify-content: center;
    background: #0b0b0b; border: 1px solid var(--line); border-radius: 6px; }
  #frame { max-width: 100%; max-height: 100%; display: block; }
  .controls { display: flex; gap: 10px; align-items: center; }
  button, select { background: #262626; color: #ddd; border: 1px solid var(--line);
    border-radius: 6px; padding: 5px 10px; font: inherit; cursor: pointer; }
  #time { font-variant-numeric: tabular-nums; min-width: 11em; }
  .track { position: relative; height: 28px; background: #1d1d1d; border-radius: 6px;
    cursor: pointer; touch-action: none; }
  .fill { position: absolute; inset: 0 auto 0 0; background: #2c3e50; border-radius: 6px; }
  .marker { position: absolute; top: 4px; bottom: 4px; width: 2px; border-radius: 1px; }
  .marker.tool { background: var(--tool); opacity: .7; }
  .marker.fail { background: var(--fail); }
  .marker.shot { background: var(--shot); top: 9px; bottom: 9px; width: 4px; }
  .marker.note { background: var(--note); top: 0; bottom: 0; width: 3px; }
  .head { position: absolute; top: -2px; bottom: -2px; width: 2px; background: #fff; }
  .legend { display: flex; gap: 12px; color: var(--dim); flex-wrap: wrap; }
  .legend i { display: inline-block; width: 8px; height: 8px; border-radius: 2px;
    margin-right: 4px; }
  aside { width: 340px; flex: none; overflow-y: auto; border-left: 1px solid var(--line);
    padding-left: 12px; }
  .event { padding: 6px 8px; border-radius: 6px; cursor: pointer; border: 1px solid transparent; }
  .event:hover { background: #1a1a1a; }
  .event.current { border-color: #3d5a73; background: #16202a; }
  .event .row { display: flex; gap: 8px; align-items: baseline; }
  .event .t { color: var(--dim); font-variant-numeric: tabular-nums; min-width: 4.5em; }
  .event .name { color: #eee; }
  .event.failed .name { color: var(--fail); }
  .event.annotation .name, .event.person_drove .name { color: var(--note); }
  .event .summary { color: var(--dim); overflow: hidden; text-overflow: ellipsis;
    white-space: nowrap; }
  .event pre { white-space: pre-wrap; word-break: break-word; background: #0d0d0d;
    padding: 6px; border-radius: 4px; margin: 6px 0 0; max-height: 240px; overflow: auto; }
  .event img { max-width: 100%; margin-top: 6px; border: 1px solid var(--line); }
  @media (max-width: 860px) {
    body { height: auto; }
    .layout { flex-direction: column; }
    .stage { min-height: 240px; }
    aside { width: auto; border-left: 0; padding-left: 0; }
  }
</style></head>
<body>
<header><h1>{NAME}</h1><span id="meta" class="dim">loading…</span>
  <a href="../recordings">all recordings</a></header>
<div class="layout">
  <section class="player">
    <div class="stage"><img id="frame" alt="recorded screen"></div>
    <div class="controls">
      <button id="play" aria-label="Play">▶</button>
      <span id="time">0:00.0 / 0:00.0</span>
      <select id="speed" aria-label="Speed">
        <option value="0.5">0.5×</option><option value="1" selected>1×</option>
        <option value="2">2×</option><option value="4">4×</option><option value="8">8×</option>
      </select>
    </div>
    <div class="track" id="track"><div class="fill" id="fill"></div><div class="head" id="head"></div></div>
    <div class="legend">
      <span><i style="background:var(--tool)"></i>action</span>
      <span><i style="background:var(--shot)"></i>screenshot</span>
      <span><i style="background:var(--fail)"></i>failed call</span>
      <span><i style="background:var(--note)"></i>annotation</span>
      <span>space: play/pause · ←/→: 1 s</span>
    </div>
  </section>
  <aside aria-label="Timeline events"><div id="events"></div></aside>
</div>
<script>
const base = location.pathname.replace(/\/$/, "");
const frameImage = document.getElementById("frame");
const playButton = document.getElementById("play");
const timeLabel = document.getElementById("time");
const speedSelect = document.getElementById("speed");
const track = document.getElementById("track");
const fill = document.getElementById("fill");
const head = document.getElementById("head");
const eventList = document.getElementById("events");

let frames = [], events = [], duration = 1, now = 0, playing = false, last = null;
let shownFrame = null, currentRow = -1, openRow = -1;

const clock = (ms) => {
  const s = Math.max(0, ms) / 1000;
  return `${Math.floor(s / 60)}:${(s % 60).toFixed(1).padStart(4, "0")}`;
};
const element = (tag, cls, text) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
};

/** Index of the last item with t_ms <= t (items sorted by t_ms), or -1. */
function lastAt(items, t) {
  let lo = 0, hi = items.length - 1, found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (items[mid].t_ms <= t) { found = mid; lo = mid + 1; } else { hi = mid - 1; }
  }
  return found;
}

function title(event) {
  if (event.kind === "annotation") return `Annotation #${event.batch}`;
  if (event.kind === "person_drove") return "Person drove";
  return event.tool;
}

function summary(event) {
  if (event.kind === "person_drove") return "input from the viewer, not replayable";
  if (event.kind === "annotation") {
    const marks = event.marks === 1 ? "1 mark" : `${event.marks} marks`;
    return event.comments.length ? `${marks} · “${event.comments.join("”, “")}”` : marks;
  }
  const args = event.args && typeof event.args === "object" ? event.args : {};
  const parts = Object.entries(args).map(([k, v]) => `${k}: ${JSON.stringify(v)}`);
  return parts.join(", ");
}

function details(event) {
  const box = element("div");
  if (event.kind === "person_drove") return box;
  if (event.kind === "annotation") {
    for (const c of event.comments) box.append(element("pre", "", c));
    return box;
  }
  box.append(element("pre", "", JSON.stringify(event.args, null, 2)));
  if (event.result) box.append(element("pre", "", event.result));
  if (event.checkpoint) {
    const img = element("img");
    img.alt = "checkpoint: the screen without the cursor";
    img.src = `${base}/${event.checkpoint}`;
    box.append(img);
  }
  return box;
}

function buildEvents() {
  eventList.replaceChildren(...events.map((event, i) => {
    const failed = event.kind === "tool_call" && !event.ok;
    const row = element("div", `event ${event.kind}${failed ? " failed" : ""}`);
    const line = element("div", "row");
    line.append(element("span", "t", clock(event.t_ms)), element("span", "name", title(event)));
    row.append(line, element("div", "summary", summary(event)));
    row.addEventListener("click", () => {
      seek(event.t_ms);
      openRow = openRow === i ? -1 : i;
      for (const old of eventList.querySelectorAll(".open")) old.remove();
      if (openRow === i) { const d = details(event); d.className = "open"; row.append(d); }
    });
    return row;
  }));
}

function buildMarkers() {
  for (const event of events) {
    let kind = "tool";
    if (event.kind === "annotation" || event.kind === "person_drove") kind = "note";
    else if (!event.ok) kind = "fail";
    else if (event.checkpoint) kind = "shot";
    const marker = element("div", `marker ${kind}`);
    marker.style.left = `${(event.t_ms / duration) * 100}%`;
    marker.title = `${clock(event.t_ms)} ${title(event)}`;
    track.append(marker);
  }
  track.append(head);
}

function render() {
  const index = lastAt(frames, now);
  const frame = frames[Math.max(index, 0)];
  if (frame && frame.index !== shownFrame) {
    shownFrame = frame.index;
    frameImage.src = `${base}/frames/${frame.index}`;
    for (const next of frames.slice(index + 1, index + 6)) {
      new Image().src = `${base}/frames/${next.index}`;
    }
  }
  const fraction = Math.min(1, now / duration);
  fill.style.width = head.style.left = `${fraction * 100}%`;
  timeLabel.textContent = `${clock(now)} / ${clock(duration)}`;
  const row = lastAt(events, now);
  if (row !== currentRow) {
    eventList.children[currentRow]?.classList.remove("current");
    eventList.children[row]?.classList.add("current");
    if (playing) eventList.children[row]?.scrollIntoView({ block: "nearest" });
    currentRow = row;
  }
}

function seek(t) { now = Math.max(0, Math.min(duration, t)); render(); }

function setPlaying(on) {
  playing = on;
  if (on && now >= duration) now = 0;
  playButton.textContent = on ? "❚❚" : "▶";
  playButton.setAttribute("aria-label", on ? "Pause" : "Play");
  last = null;
}

function tick(stamp) {
  if (playing) {
    if (last !== null) now += (stamp - last) * Number(speedSelect.value);
    last = stamp;
    if (now >= duration) { now = duration; setPlaying(false); }
    render();
  }
  requestAnimationFrame(tick);
}

function seekFromPointer(event) {
  const rect = track.getBoundingClientRect();
  seek(((event.clientX - rect.left) / rect.width) * duration);
}

track.addEventListener("pointerdown", (event) => {
  track.setPointerCapture(event.pointerId);
  seekFromPointer(event);
});
track.addEventListener("pointermove", (event) => { if (event.buttons) seekFromPointer(event); });
playButton.addEventListener("click", () => setPlaying(!playing));
document.addEventListener("keydown", (event) => {
  if (event.target.tagName === "SELECT") return;
  if (event.key === " ") { event.preventDefault(); setPlaying(!playing); }
  if (event.key === "ArrowRight") seek(now + 1000);
  if (event.key === "ArrowLeft") seek(now - 1000);
});

async function load() {
  const response = await fetch(`${base}/timeline`);
  if (!response.ok) {
    document.getElementById("meta").textContent = await response.text();
    return;
  }
  const data = await response.json();
  frames = data.frames;
  events = data.events;
  const ends = [data.meta.duration_ms ?? 0, ...frames.map((f) => f.t_ms),
    ...events.map((e) => e.t_ms + (e.duration_ms ?? 0))];
  duration = Math.max(1, ...ends);
  const started = new Date(data.meta.started_unix * 1000).toLocaleString();
  const state = data.recording ? " · still recording, reload for more" : "";
  document.getElementById("meta").textContent =
    `${started} · ${data.meta.screen} · ${clock(duration)} · ${frames.length} frames · ${events.length} events${state}`;
  buildEvents();
  buildMarkers();
  render();
}

load();
requestAnimationFrame(tick);
</script>
</body></html>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_resolve_from_the_page_without_the_site_root() {
        let name = RecordingName::new("demo").expect("a plain name");
        let summary = RecordingSummary {
            name: "demo".to_owned(),
            started_unix: 1,
            duration_ms: Some(1500),
            frames: 2,
            events: 3,
        };
        for page in [list_html(&[summary]), player_html(&name)] {
            for pattern in ["\"/", "'/", "`/", "location.host", "://"] {
                assert!(!page.contains(pattern), "page contains {pattern:?}");
            }
        }
        assert!(list_html(&[]).contains(r#"href="../view""#));
        assert!(player_html(&name).contains(r#"href="../recordings""#));
    }
}
