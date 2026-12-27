use crate::core::install::{Install, Installs, load_installs};
use crate::core::instance::{Instance, Instances, load_instances};
use crate::core::settings::{Settings, Theme, load_settings};
use crate::core::utils::launch_game;
use crate::vs::api::{FeedEntry, load_news_feed};
use egui_dock::DockState;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tab {
    Instances,
    Installs,
    News,
    Settings,
}

pub const TABS: &[Tab] = &[Tab::Instances, Tab::Installs, Tab::News, Tab::Settings];

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub layout: DockState<Tab>,
    pub window_size: Option<[f32; 2]>,
    pub window_maximized: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            layout: default_layout(),
            window_size: None,
            window_maximized: false,
        }
    }
}

pub fn default_layout() -> DockState<Tab> {
    DockState::new(TABS.to_vec())
}

pub enum NewsFeed {
    Loading(Receiver<Result<Vec<FeedEntry>, String>>),
    Loaded(Vec<FeedEntry>),
    Failed(String),
}

/// Editable copy of the selected instance, owned by the UI.
#[derive(Default, PartialEq)]
pub struct InstanceDraft {
    pub id: String,
    pub name: String,
    pub install_id: Option<String>,
}

impl InstanceDraft {
    pub fn from_instance(instance: &Instance) -> Self {
        Self {
            id: instance.id.clone(),
            name: instance.name.clone(),
            install_id: instance.install_id.clone(),
        }
    }
}

/// State changes requested by the UI, applied after the frame is drawn.
pub enum Action {
    Refresh,
    LoadNews,
    SetActiveInstance(String),
    SelectInstance(String),
    SelectInstall(String),
    Launch(String),
    SaveInstance {
        id: String,
        name: String,
        install_id: Option<String>,
    },
    SetTheme(Theme),
    ResetLayout,
    FocusTab(Tab),
}

pub struct AppState {
    pub cwd: PathBuf,
    pub settings: Settings<UiSettings>,
    pub installs: Installs,
    pub instances: Instances,
    pub news: NewsFeed,
    /// id of the install shown in the details panel, not persisted
    pub selected_install: Option<String>,
    /// id of the instance shown in the details panel, not persisted
    pub selected_instance: Option<String>,
}

impl AppState {
    pub fn load(cwd: &Path) -> Self {
        Self {
            cwd: cwd.to_owned(),
            settings: load_settings(cwd),
            installs: load_installs(cwd),
            instances: load_instances(cwd),
            news: NewsFeed::Loaded(Vec::new()),
            selected_install: None,
            selected_instance: None,
        }
    }

    pub fn apply(&mut self, action: Action) {
        match action {
            Action::Refresh => self.reload(),
            Action::LoadNews => self.news = load_news(),
            Action::SetActiveInstance(id) => self.settings.active_instance = Some(id),
            Action::SelectInstance(id) => self.selected_instance = Some(id),
            Action::SelectInstall(id) => self.selected_install = Some(id),
            Action::Launch(id) => self.launch(&id),
            Action::SaveInstance {
                id,
                name,
                install_id,
            } => {
                if let Some(instance) = self.instances.get_mut(&id) {
                    instance.name = name;
                    instance.install_id = install_id;
                    if let Err(e) = instance.save() {
                        log::error!("saving `{id}` failed: {e}");
                    }
                }
            }
            Action::SetTheme(theme) => self.settings.theme = theme,
            // dock layout is owned by the app
            Action::FocusTab(_) | Action::ResetLayout => {}
        }
    }

    /// Background work is running, the UI polls for results while this is true.
    pub fn is_busy(&self) -> bool {
        matches!(self.news, NewsFeed::Loading(_))
    }

    pub fn poll(&mut self) {
        if let NewsFeed::Loading(rx) = &self.news {
            self.news = match rx.try_recv() {
                Ok(Ok(entries)) => NewsFeed::Loaded(entries),
                Ok(Err(e)) => NewsFeed::Failed(e),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    NewsFeed::Failed("news task stopped".to_string())
                }
            };
        }
    }

    fn launch(&self, id: &str) {
        let result = self
            .instances
            .get(id)
            .and_then(|instance| Some((instance, self.install_of(instance)?)))
            .ok_or_else(|| io::Error::other("missing instance or install"))
            .and_then(|(instance, install)| launch_game(&install.path, &instance.path));
        match result {
            Ok(pid) => log::info!("launched `{id}` (pid {pid})"),
            Err(e) => log::error!("launching `{id}` failed: {e}"),
        }
    }

    pub fn reload(&mut self) {
        self.installs = load_installs(&self.cwd);
        self.instances = load_instances(&self.cwd);
    }

    pub fn active(&self) -> Option<&Instance> {
        self.settings
            .active_instance
            .as_ref()
            .and_then(|id| self.instances.get(id))
    }

    /// Selected instance, falls back to the active one, then the first by name.
    pub fn selected_instance(&self) -> Option<&Instance> {
        self.selected_instance
            .as_ref()
            .and_then(|id| self.instances.get(id))
            .or_else(|| self.active())
            .or_else(|| self.instances.values().min_by(|a, b| a.name.cmp(&b.name)))
    }

    /// Selected install, falls back to the first by id.
    pub fn selected_install(&self) -> Option<&Install> {
        self.selected_install
            .as_ref()
            .and_then(|id| self.installs.get(id))
            .or_else(|| self.installs.values().min_by(|a, b| a.id.cmp(&b.id)))
    }

    pub fn install_of(&self, instance: &Instance) -> Option<&Install> {
        instance
            .install_id
            .as_ref()
            .and_then(|id| self.installs.get(id))
    }
}

fn load_news() -> NewsFeed {
    let (tx, rx) = channel();
    tokio::spawn(async move {
        let result = load_news_feed().await.map_err(|e| {
            log::error!("failed to load news feed: {e}");
            e.to_string()
        });
        // receiver is gone if the feed was reloaded meanwhile
        let _ = tx.send(result);
    });
    NewsFeed::Loading(rx)
}
