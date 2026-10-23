use std::collections::{BTreeMap, VecDeque};

use wayai_core::AppId;

use super::app::App;

/// Every running app, plus the most recently exited ones so their logs and exit status can
/// still be read. Ids are never reused.
#[derive(Debug, Default)]
pub struct AppRegistry {
    apps: BTreeMap<AppId, App>,
    /// Exited apps still kept, oldest exit first.
    exited: VecDeque<AppId>,
    last_id: u32,
}

impl AppRegistry {
    /// How many exited apps are kept before the oldest is forgotten.
    pub const KEPT_EXITED: usize = 16;

    pub fn allocate_id(&mut self) -> AppId {
        self.last_id += 1;
        AppId::new(self.last_id)
    }

    pub fn insert(&mut self, app: App) {
        self.apps.insert(app.id(), app);
    }

    pub fn get(&self, id: AppId) -> Option<&App> {
        self.apps.get(&id)
    }

    pub fn get_mut(&mut self, id: AppId) -> Option<&mut App> {
        self.apps.get_mut(&id)
    }

    /// Whether `app` was launched in the background and not switched to since.
    pub fn is_background(&self, app: Option<AppId>) -> bool {
        app.and_then(|id| self.apps.get(&id))
            .is_some_and(App::is_background)
    }

    /// Running apps, oldest launch first.
    pub fn running(&self) -> impl Iterator<Item = &App> {
        self.apps.values().filter(|app| app.is_running())
    }

    pub fn running_count(&self) -> usize {
        self.running().count()
    }

    /// Notes that `id` exited. Returns the apps forgotten to stay within
    /// [`Self::KEPT_EXITED`].
    pub fn record_exit(&mut self, id: AppId) -> Vec<App> {
        self.exited.retain(|&exited| exited != id);
        self.exited.push_back(id);
        let excess = self.exited.len().saturating_sub(Self::KEPT_EXITED);
        self.exited
            .drain(..excess)
            .filter_map(|old| self.apps.remove(&old))
            .collect()
    }

    /// Notes that `id` is running again.
    pub fn record_restart(&mut self, id: AppId) {
        self.exited.retain(|&exited| exited != id);
    }
}
