use crate::core::install::Install;
use crate::core::instance::Instance;
use crate::core::settings::Settings;
use crate::ui::news::NewsFeed;
use crate::vs::api::Downloads;
use freya::radio::*;

/// Global app state, shared through a single radio station.
pub struct AppState {
    pub settings: Settings,
    pub installs: Vec<Install>,
    pub instances: Vec<Instance>,
    /// id of the selected instance, see [`AppState::selected`]
    pub selected_instance: Option<String>,
    pub downloads: Downloads,
    pub news: NewsFeed,
}

impl AppState {
    pub fn new(settings: Settings, installs: Vec<Install>, instances: Vec<Instance>) -> Self {
        Self {
            settings,
            installs,
            instances,
            selected_instance: None,
            downloads: Downloads::default(),
            news: NewsFeed::default(),
        }
    }

    pub fn install(&self, id: &str) -> Option<&Install> {
        self.installs.iter().find(|install| install.id == id)
    }

    pub fn instance(&self, id: &str) -> Option<&Instance> {
        self.instances.iter().find(|instance| instance.id == id)
    }

    pub fn instance_mut(&mut self, id: &str) -> Option<&mut Instance> {
        self.instances.iter_mut().find(|instance| instance.id == id)
    }

    /// Resolve the install an instance points to.
    pub fn install_of(&self, instance: &Instance) -> Option<&Install> {
        instance
            .install_id
            .as_deref()
            .and_then(|id| self.install(id))
    }

    /// The selected instance, falling back to the first one when nothing
    /// is selected or the selected instance no longer exists.
    pub fn selected(&self) -> Option<&Instance> {
        self.selected_instance
            .as_deref()
            .and_then(|id| self.instance(id))
            .or_else(|| self.instances.first())
    }
}

#[derive(PartialEq, Eq, Clone, Copy, Debug, Hash, PartialOrd, Ord)]
pub enum AppChannel {
    Settings,
    Installs,
    Instances,
    Downloads,
    News,
}

impl RadioChannel<AppState> for AppChannel {
    fn derive_channel(self, _state: &AppState) -> Vec<Self> {
        match self {
            Self::Installs => vec![
                Self::Installs,
                Self::Instances, // propagate install updates
            ],
            c => vec![c],
        }
    }
}
