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

/// State changes requested by the UI, applied after the frame is drawn.
pub enum Action {
    Refresh,
    LoadNews,
    SelectInstance(String),
    Launch(String),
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
}

impl AppState {
    pub fn load(cwd: &Path) -> Self {
        Self {
            cwd: cwd.to_owned(),
            settings: load_settings(cwd),
            installs: load_installs(cwd),
            instances: load_instances(cwd),
            news: NewsFeed::Loaded(Vec::new()),
        }
    }

    pub fn apply(&mut self, action: Action) {
        match action {
            Action::Refresh => self.reload(),
            Action::LoadNews => self.news = load_news(),
            Action::SelectInstance(id) => self.settings.active_instance = Some(id),
            Action::Launch(id) => self.launch(&id),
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
