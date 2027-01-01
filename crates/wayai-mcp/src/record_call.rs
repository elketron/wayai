//! Recording context belongs to a single tool invocation, even when requests
//! overlap on one MCP connection.
use std::sync::{Arc, OnceLock};

use rmcp::model::{CallToolRequestParams, CallToolResult, Extensions};
use serde_json::Value;
use wayai_record::{PendingCall, Recorder};

/// The clean PNG produced alongside the screenshot for this call.
pub type Checkpoint = Arc<OnceLock<Vec<u8>>>;

pub struct RecordedCall {
    call: PendingCall,
    checkpoint: Option<Checkpoint>,
}

impl RecordedCall {
    pub fn begin(
        recorder: &Recorder,
        request: &CallToolRequestParams,
        extensions: &mut Extensions,
    ) -> Option<Self> {
        let tool = request.name.as_ref();
        if matches!(
            tool,
            "start_recording" | "stop_recording" | "list_recordings" | "replay"
        ) {
            return None;
        }
        let args = request.arguments.clone().map_or(Value::Null, Value::Object);
        let call = recorder.begin_call(tool, args)?;
        let checkpoint = (tool == "screenshot").then(Checkpoint::default);
        if let Some(slot) = &checkpoint {
            extensions.insert(Arc::clone(slot));
        }
        Some(Self { call, checkpoint })
    }

    pub fn finish(self, result: &CallToolResult) {
        let ok = result.is_error != Some(true);
        let png = self
            .checkpoint
            .as_ref()
            .and_then(|slot| slot.get())
            .filter(|_| ok);
        let output: Vec<&str> = result
            .content
            .iter()
            .filter_map(|block| block.as_text())
            .map(|text| text.text.as_str())
            .collect();
        self.call
            .finish(ok, &output.join("\n"), png.map(Vec::as_slice));
    }
}
