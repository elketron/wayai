//! A stand-in compositor for tests: every screenshot is the same black screen.

use wayai_core::{Command, CommandError, CommandSink, Resolution, Screenshot};

pub struct StillScreen;

impl CommandSink for StillScreen {
    fn send(&self, command: Command) -> Result<(), CommandError> {
        if let Command::Screenshot(reply) | Command::CleanScreenshot(reply) = command {
            let size = Resolution::new(8, 6).expect("8x6 is valid");
            let shot =
                Screenshot::new(size, [0, 0, 0, 255].repeat(48)).expect("48 pixels fill 8x6");
            let _ = reply.send(Ok(shot));
        }
        Ok(())
    }
}
