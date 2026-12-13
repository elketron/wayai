use wayai_core::{CompositorFactory, ManagedCompositor};

use crate::{CompositorConfig, spawn};

/// Spawns a fresh compositor from a template [`CompositorConfig`] for each session.
#[derive(Debug, Clone)]
pub struct CompositorSpawner {
    config: CompositorConfig,
}

impl CompositorSpawner {
    #[must_use]
    pub fn new(config: CompositorConfig) -> Self {
        Self { config }
    }
}

impl CompositorFactory for CompositorSpawner {
    fn spawn(&self) -> Result<Box<dyn ManagedCompositor>, String> {
        let mut config = self.config.clone();
        // Each session picks its own free Wayland socket.
        config.socket_name = None;
        let running = spawn(config).map_err(|err| err.to_string())?;
        Ok(Box::new(running))
    }
}
