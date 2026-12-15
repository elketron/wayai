use std::time::Duration;

use rmcp::model::ContentBlock;
use serde::Deserialize;
use tokio::time::{Instant, sleep_until};
use wayai_core::{Command, request};

use crate::image;
use crate::params::CaptureOffsets;
use crate::shared::Shared;
use crate::tool_result::ToolResult;

/// Validate before the action runs, so a bad delay can never cause a duplicate click.
#[derive(Debug, Default, Deserialize)]
#[serde(try_from = "Option<CaptureOffsets>")]
pub struct CapturePlan(Vec<Duration>);

impl TryFrom<Option<CaptureOffsets>> for CapturePlan {
    type Error = &'static str;

    fn try_from(value: Option<CaptureOffsets>) -> Result<Self, Self::Error> {
        let offsets = match value {
            None => return Ok(Self::default()),
            Some(CaptureOffsets::One(ms)) => vec![ms],
            Some(CaptureOffsets::Several(times)) => times,
        };
        if !(1..=5).contains(&offsets.len())
            || offsets.iter().any(|&ms| ms > 5000)
            || offsets.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err("screenshot_ms needs 1–5 increasing offsets in 0..=5000 ms");
        }
        Ok(Self(
            offsets.into_iter().map(Duration::from_millis).collect(),
        ))
    }
}

impl CapturePlan {
    pub async fn finish(self, shared: &Shared, result: ToolResult) -> ToolResult {
        let mut result = result?;
        if result.is_error == Some(true) || self.0.is_empty() {
            return Ok(result);
        }
        let start = Instant::now();
        let mut frames = Vec::new();
        for offset in self.0 {
            if start.elapsed() < offset {
                sleep_until(start + offset).await;
            }
            let shot = request(shared.sink.as_ref(), Command::Screenshot).await;
            let elapsed = start.elapsed().as_millis();
            let Ok(shot) = shot else {
                result.content.push(ContentBlock::text(
                    "Action succeeded but capture failed; call screenshot to check the screen.",
                ));
                break;
            };
            // Encode off the runtime, without delaying subsequent captures.
            let size = shot.resolution();
            let encoding = tokio::task::spawn_blocking(move || image::png_base64(&shot));
            frames.push((elapsed, size, encoding));
        }
        for (elapsed, size, encoding) in frames {
            let block = match encoding.await {
                Ok(Ok(png)) => ContentBlock::image(png, "image/png"),
                _ => ContentBlock::text(
                    "Image encoding failed; call screenshot to check the screen.",
                ),
            };
            result
                .content
                .push(ContentBlock::text(format!("+{elapsed} ms · {size}")));
            result.content.push(block);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use crate::params::{Action, KeyParams};
    use serde_json::json;

    #[test]
    fn invalid_capture_plans_fail_before_dispatch() {
        for offsets in [
            json!([]),
            json!([5, 5]),
            json!([5, 0]),
            json!(5001),
            json!([0, 1, 2, 3, 4, 5]),
        ] {
            let args = json!({"key": "Return", "screenshot_ms": offsets});
            assert!(serde_json::from_value::<Action<KeyParams>>(args).is_err());
        }
    }
}
