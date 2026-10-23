use std::collections::BTreeMap;

use wayai_core::AppId;

use super::app::App;

/// Every app launched this session, by id. Ids are never reused.
#[derive(Debug, Default)]
pub struct AppRegistry {
    apps: BTreeMap<AppId, App>,
    last_id: u32,
}

impl AppRegistry {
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

    /// Oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &App> {
        self.apps.values()
    }

    pub fn running_count(&self) -> usize {
        self.apps.values().filter(|app| app.is_running()).count()
    }
}
