use crate::core::client_settings::{ClientFile, ClientSettings, ClientSettingsError, ClientValues};
use crate::core::install::{Install, Installs, load_installs};
use crate::core::instance::{BROKEN_CONFIG_NAME, Instance, Instances, load_instances};
use crate::core::mods::install_archive;
use crate::core::running::GameMonitor;
use crate::core::settings::{Settings, Theme, lenient, load_settings, or_default};
use crate::core::utils::{get_folder_size, launch_game};
use crate::vs::api::{Downloads, FeedEntry, load_news_feed, load_versions};
use crate::vs::moddb::{
    ModDbError, ModDetails, ModQuery, ModSpec, ModSummary, Release, Tag, download_file,
    game_versions, install_information, mod_details, search_mods, tags,
};
use crate::vs::{
    DownloadStage, PARTIAL_SUFFIX, Progress, archive_version, cache_dir, clear_cache, download_vs,
    unpack_vs,
};
use egui_dock::DockState;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt::Display;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};
use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tab {
    Instances,
    /// mods of the active instance
    Mods,
    /// browse the mods of the ModDB
    ModDb,
    Installs,
    News,
    Settings,
}

const SECS_PER_DAY: u64 = 24 * 60 * 60;
/// how often running games are looked up, the UI repaints at least this often
pub const RUNNING_SCAN_INTERVAL: Duration = Duration::from_secs(2);
/// errors kept for the status bar, older ones are dropped
const MAX_ERRORS: usize = 20;

/// Error shown in the status bar.
pub struct ErrorEntry {
    pub time: chrono::DateTime<chrono::Local>,
    pub message: String,
}

/// Case-insensitive order for names and ids in tables, ties by exact text.
pub fn cmp_names(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

pub const TABS: &[Tab] = &[
    Tab::Instances,
    Tab::Mods,
    Tab::ModDb,
    Tab::Installs,
    Tab::News,
    Tab::Settings,
];

/// Missing or invalid fields use their defaults, see [`lenient`].
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    /// format may change with `egui_dock` updates
    #[serde(deserialize_with = "layout_or_default")]
    pub layout: DockState<Tab>,
    #[serde(deserialize_with = "or_default")]
    pub window_size: Option<[f32; 2]>,
    #[serde(deserialize_with = "or_default")]
    pub window_maximized: bool,
    #[serde(deserialize_with = "or_default")]
    pub zoom: Option<f32>,
}

/// Tabs added after the layout was saved are appended to its first area.
fn layout_or_default<'de, D: Deserializer<'de>>(d: D) -> Result<DockState<Tab>, D::Error> {
    let mut layout: DockState<Tab> = lenient(d)?.unwrap_or_else(default_layout);
    let missing: Vec<Tab> = TABS
        .iter()
        .filter(|tab| layout.find_tab(tab).is_none())
        .copied()
        .collect();
    missing
        .into_iter()
        .for_each(|tab| layout.push_to_first_leaf(tab));
    Ok(layout)
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            layout: default_layout(),
            window_size: None,
            window_maximized: false,
            zoom: None,
        }
    }
}

pub fn default_layout() -> DockState<Tab> {
    DockState::new(TABS.to_vec())
}

/// Result of a background task, polled by the UI.
pub enum Fetch<T> {
    Loading(Receiver<Result<T, String>>),
    Loaded(T),
    Failed(String),
}

impl<T: Send + 'static> Fetch<T> {
    /// Runs `task` in the background, `name` is used in logs and errors.
    fn spawn<E: Display>(
        name: &'static str,
        task: impl Future<Output = Result<T, E>> + Send + 'static,
    ) -> Self {
        let (tx, rx) = channel();
        tokio::spawn(async move {
            let result = task.await.map_err(|e| {
                log::error!("failed to load {name}: {e}");
                e.to_string()
            });
            // receiver is gone if it was reloaded meanwhile
            let _ = tx.send(result);
        });
        Self::Loading(rx)
    }

    /// Runs blocking `task` on a worker thread, `name` is used in logs and errors.
    fn spawn_blocking<E: Display>(
        name: &'static str,
        task: impl FnOnce() -> Result<T, E> + Send + 'static,
    ) -> Self {
        let (tx, rx) = channel();
        tokio::task::spawn_blocking(move || {
            let result = task().map_err(|e| {
                log::error!("failed to {name}: {e}");
                e.to_string()
            });
            let _ = tx.send(result);
        });
        Self::Loading(rx)
    }

    fn poll(&mut self) {
        if let Self::Loading(rx) = self {
            *self = match rx.try_recv() {
                Ok(Ok(value)) => Self::Loaded(value),
                Ok(Err(e)) => Self::Failed(e),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Self::Failed("task stopped".to_string()),
            };
        }
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading(_))
    }
}

pub type NewsFeed = Fetch<Vec<FeedEntry>>;

/// What a mod update check was made for, a change starts a new check.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ModUpdateKey {
    game_version: String,
    specs: Vec<ModSpec>,
}

/// ModDB update check of the active instance's mods.
pub struct ModUpdates {
    key: ModUpdateKey,
    /// newest compatible version by mod id, only mods the ModDB offers one for
    pub result: Fetch<HashMap<String, String>>,
}

impl ModUpdates {
    /// Newer version of an installed mod, `None` while loading or if it is current.
    pub fn newer_version(&self, mod_id: &str, installed: &str) -> Option<&str> {
        let Fetch::Loaded(offered) = &self.result else {
            return None;
        };
        offered
            .get(mod_id)
            .map(String::as_str)
            .filter(|offered| is_newer(installed, offered))
    }
}

/// `offered` is newer by semver, or just different if either does not parse.
fn is_newer(installed: &str, offered: &str) -> bool {
    match (
        semver::Version::parse(installed),
        semver::Version::parse(offered),
    ) {
        (Ok(installed), Ok(offered)) => offered > installed,
        _ => installed != offered,
    }
}

/// Tags and game versions of the ModDB, for the browser filters.
pub struct ModDbLists {
    pub tags: Fetch<Vec<Tag>>,
    /// oldest first
    pub game_versions: Fetch<Vec<Tag>>,
}

impl ModDbLists {
    fn is_loading(&self) -> bool {
        self.tags.is_loading() || self.game_versions.is_loading()
    }

    fn has_failed(&self) -> bool {
        matches!(self.tags, Fetch::Failed(_)) || matches!(self.game_versions, Fetch::Failed(_))
    }
}

/// ModDB mod list for some game versions, other filters are applied by the UI.
pub struct ModSearch {
    /// version names, all mods if empty
    pub game_versions: Vec<String>,
    /// identifies this search, results of a new one replace the old
    pub started: Instant,
    pub result: Fetch<Vec<ModSummary>>,
}

/// Download of a ModDB release into an instance's Mods folder.
pub struct ModDownload {
    pub file_name: String,
    /// installed archive
    pub result: Fetch<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallStage {
    Verifying,
    Downloading,
    Unpacking,
}

/// Download and unpack of a new install.
pub struct InstallTask {
    pub id: String,
    /// latest progress, the callbacks overwrite it
    pub progress: watch::Receiver<(InstallStage, Progress)>,
    pub result: Fetch<()>,
    /// set to stop download or unpack, the task cleans up before it ends
    pub cancel: Arc<AtomicBool>,
}

impl InstallTask {
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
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
    LoadVersions,
    /// check the active instance's mods for updates again
    CheckModUpdates,
    /// list the ModDB mods for these game versions, also loads missing filter lists
    SearchModDb(Vec<String>),
    /// load ModDB lists and mods again, the browser searches on its next frame
    RefreshModDb,
    /// load the releases of a ModDB mod by its numeric id or modinfo id, again only if it failed
    LoadModDetails(String),
    /// open the release modal of a ModDB mod, owned by the app, loads its releases
    PickRelease {
        /// numeric id or modinfo id, see [`Action::LoadModDetails`]
        lookup: String,
        name: String,
    },
    /// download a release into the instance's Mods, other archives of the mod are replaced
    DownloadMod {
        instance_id: String,
        /// numeric ModDB id
        mod_id: i64,
        release: Release,
    },
    SetActiveInstance(String),
    SelectInstance(String),
    /// select an instance, scroll to its row and focus the Instances tab, active stays
    ShowInstance(String),
    SelectInstall(String),
    Launch(String),
    DeleteInstall(String),
    /// delete the instance folder with all user data, refused while it runs
    DeleteInstance(String),
    DownloadInstall {
        id: String,
        version: String,
    },
    /// unpack a local installer or game archive, the file is kept
    UnpackInstall {
        id: String,
        archive: PathBuf,
    },
    CancelInstall,
    /// create the instance folder with its config and `Mods`, then select it
    CreateInstance {
        name: String,
        install_id: Option<String>,
    },
    /// delete cached archives older than the given days, all with `None`
    ClearCache(Option<u64>),
    SaveInstance {
        id: String,
        name: String,
        install_id: Option<String>,
    },
    SetTheme(Theme),
    SetLogLevel(log::LevelFilter),
    /// show an error in the status bar, it is logged too
    ReportError(String),
    ClearErrors,
    /// write the edited values to the instance's `clientsettings.json`, refused while it runs
    SaveClientSettings {
        id: String,
        values: ClientValues,
    },
    /// set `modPaths` to the game and the instance Mods folder
    FixModPaths(String),
    /// edit `disabledMods` of the instance, refused while it runs
    SetModEnabled {
        id: String,
        mod_id: String,
        version: String,
        enabled: bool,
    },
    /// delete the kept unreadable config of an instance
    DeleteBrokenConfig(String),
    ResetLayout,
    FocusTab(Tab),
}

pub struct AppState {
    pub cwd: PathBuf,
    pub settings: Settings<UiSettings>,
    pub installs: Installs,
    pub instances: Instances,
    pub news: NewsFeed,
    /// available game versions, loaded on startup and refresh
    pub versions: Fetch<Downloads>,
    /// running or failed install download, removed on success
    pub install_task: Option<InstallTask>,
    /// update checks by instance id, kept when switching instances
    mod_updates: HashMap<String, ModUpdates>,
    /// `None` until the ModDB tab is first shown
    pub moddb_lists: Option<ModDbLists>,
    /// `None` until the ModDB tab is first shown
    pub mod_search: Option<ModSearch>,
    /// releases by the numeric id or modinfo id they were loaded with, loaded when a download
    /// is picked
    pub mod_details: HashMap<String, Fetch<ModDetails>>,
    /// running downloads by instance id and numeric ModDB id, removed when done
    pub mod_downloads: HashMap<(String, i64), ModDownload>,
    /// errors of user actions, newest last, cleared by the user
    pub errors: Vec<ErrorEntry>,
    /// formatted size of the download cache, `None` if it is missing
    pub cache_size: Option<String>,
    /// id of the install shown in the details panel, not persisted
    pub selected_install: Option<String>,
    /// id of the instance shown in the details panel, not persisted
    pub selected_instance: Option<String>,
    /// ids of instances with a running game, also games not launched by this app
    pub running: HashSet<String>,
    /// `None` if the process list is not available, running games are not shown then
    game_monitor: Option<GameMonitor>,
    last_running_scan: Option<Instant>,
}

impl AppState {
    pub fn load(cwd: &Path) -> Self {
        let settings: Settings<UiSettings> = load_settings(cwd);
        // before loading the rest, so its logs use the configured level
        log::set_max_level(settings.log_level);
        let game_monitor = GameMonitor::new();
        let mut state = Self {
            cwd: cwd.to_owned(),
            settings,
            installs: load_installs(cwd),
            instances: load_instances(cwd),
            news: NewsFeed::Loaded(Vec::new()),
            versions: Fetch::Loaded(Downloads::default()),
            install_task: None,
            mod_updates: HashMap::new(),
            moddb_lists: None,
            mod_search: None,
            mod_details: HashMap::new(),
            mod_downloads: HashMap::new(),
            errors: Vec::new(),
            cache_size: get_folder_size(&cache_dir()),
            selected_install: None,
            selected_instance: None,
            running: HashSet::new(),
            game_monitor: None,
            last_running_scan: None,
        };
        match game_monitor {
            Ok(monitor) => state.game_monitor = Some(monitor),
            Err(e) => state.report_error(format!("running games cannot be detected: {e}")),
        }
        state.scan_running();
        state
    }

    /// Updates [`Self::running`] from the process list.
    fn scan_running(&mut self) {
        let Some(monitor) = &mut self.game_monitor else {
            return;
        };
        let data_paths = monitor.running_data_paths();
        let running: HashSet<String> = self
            .instances
            .values()
            .filter(|instance| {
                std::fs::canonicalize(&instance.path).is_ok_and(|path| data_paths.contains(&path))
            })
            .map(|instance| instance.id.clone())
            .collect();
        if running != self.running {
            log::info!("running instances: {running:?}");
            // the game writes its settings on exit, its mod browser installs mods
            self.instances
                .values_mut()
                .filter(|instance| {
                    self.running.contains(&instance.id) && !running.contains(&instance.id)
                })
                .for_each(|instance| {
                    instance.client = ClientFile::load(&instance.path);
                    instance.reload_mods();
                });
            self.running = running;
        }
        self.last_running_scan = Some(Instant::now());
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.running.contains(id)
    }

    pub fn apply(&mut self, action: Action) {
        match action {
            Action::Refresh => {
                self.reload();
                // checked again on the next poll
                self.mod_updates.clear();
                self.apply(Action::RefreshModDb);
                self.apply(Action::LoadVersions);
            }
            Action::LoadNews => self.news = Fetch::spawn("news feed", load_news_feed()),
            Action::LoadVersions => self.versions = Fetch::spawn("versions", load_versions()),
            Action::CheckModUpdates => {
                if let Some(id) = self.settings.active_instance.as_ref() {
                    // checked again on the next poll
                    self.mod_updates.remove(id);
                }
            }
            Action::SearchModDb(versions) => self.search_moddb(versions),
            Action::RefreshModDb => {
                self.moddb_lists = None;
                self.mod_search = None;
                self.mod_details.clear();
            }
            Action::LoadModDetails(lookup) => {
                if self
                    .mod_details
                    .get(&lookup)
                    .is_none_or(|details| matches!(details, Fetch::Failed(_)))
                {
                    let id = lookup.clone();
                    let details = async move { mod_details(&id).await };
                    self.mod_details
                        .insert(lookup, Fetch::spawn("mod details", details));
                }
            }
            // the modal is owned by the app
            Action::PickRelease { lookup, .. } => self.apply(Action::LoadModDetails(lookup)),
            Action::DownloadMod {
                instance_id,
                mod_id,
                release,
            } => self.download_mod(instance_id, mod_id, release),
            Action::SetActiveInstance(id) => self.settings.active_instance = Some(id),
            Action::SelectInstance(id) => self.selected_instance = Some(id),
            // the filter and the tab are owned by the app
            Action::ShowInstance(id) => self.selected_instance = Some(id),
            Action::SelectInstall(id) => self.selected_install = Some(id),
            Action::Launch(id) => self.launch(&id),
            Action::DownloadInstall { id, version } => self.download_install(id, version),
            Action::UnpackInstall { id, archive } => self.unpack_install(id, archive),
            Action::CancelInstall => self.cancel_install(),
            Action::CreateInstance { name, install_id } => {
                if let Some(id) = self.create_instance(name, install_id) {
                    self.selected_instance = Some(id);
                }
            }
            Action::ReportError(message) => self.report_error(message),
            Action::ClearErrors => self.errors.clear(),
            Action::DeleteBrokenConfig(id) => {
                let deleted = self.instances.get_mut(&id).map(|instance| {
                    std::fs::remove_file(instance.path.join(BROKEN_CONFIG_NAME))
                        .inspect(|()| instance.has_broken_config = false)
                });
                if let Some(Err(e)) = deleted {
                    self.report_error(format!(
                        "deleting {BROKEN_CONFIG_NAME} of `{id}` failed: {e}"
                    ));
                }
            }
            Action::ClearCache(max_age_days) => {
                if self.is_installing() {
                    log::warn!("not clearing the cache while an install runs");
                    return;
                }
                let max_age = max_age_days.map(|days| Duration::from_secs(days * SECS_PER_DAY));
                if let Err(e) = clear_cache(max_age) {
                    self.report_error(format!("clearing the cache failed: {e}"));
                }
                self.cache_size = get_folder_size(&cache_dir());
            }
            Action::DeleteInstance(id) => self.delete_instance(&id),
            Action::SaveClientSettings { id, values } => {
                self.edit_client_settings(&id, |settings, _| settings.apply(&values));
            }
            Action::FixModPaths(id) => {
                self.edit_client_settings(&id, |settings, mods| settings.fix_mod_paths(mods));
            }
            Action::SetModEnabled {
                id,
                mod_id,
                version,
                enabled,
            } => self.edit_client_settings(&id, |settings, _| {
                settings.set_mod_enabled(&mod_id, &version, enabled)
            }),
            Action::DeleteInstall(id) => {
                if let Some(install) = self.installs.get(&id) {
                    match std::fs::remove_dir_all(&install.path) {
                        Ok(()) => log::info!("deleted install `{id}`"),
                        Err(e) => self.report_error(format!("deleting install `{id}` failed: {e}")),
                    }
                }
                self.installs = load_installs(&self.cwd);
            }
            Action::SaveInstance {
                id,
                name,
                install_id,
            } => {
                let saved = self.instances.get_mut(&id).map(|instance| {
                    instance.name = name;
                    instance.install_id = install_id;
                    instance.save()
                });
                if let Some(Err(e)) = saved {
                    self.report_error(format!("saving `{id}` failed: {e}"));
                }
            }
            Action::SetTheme(theme) => self.settings.theme = theme,
            Action::SetLogLevel(level) => {
                self.settings.log_level = level;
                log::set_max_level(level);
            }
            // dock layout is owned by the app
            Action::FocusTab(_) | Action::ResetLayout => {}
        }
    }

    /// Background work is running, the UI polls for results while this is true.
    pub fn is_busy(&self) -> bool {
        self.news.is_loading()
            || self.versions.is_loading()
            || self.is_installing()
            || self
                .mod_updates
                .values()
                .any(|updates| updates.result.is_loading())
            || self
                .moddb_lists
                .as_ref()
                .is_some_and(ModDbLists::is_loading)
            || self
                .mod_search
                .as_ref()
                .is_some_and(|search| search.result.is_loading())
            || self.mod_details.values().any(Fetch::is_loading)
            || !self.mod_downloads.is_empty()
    }

    /// An install task is downloading, unpacking or cleaning up.
    pub fn is_installing(&self) -> bool {
        self.install_task
            .as_ref()
            .is_some_and(|task| task.result.is_loading())
    }

    pub fn poll(&mut self) {
        self.news.poll();
        self.versions.poll();
        self.check_mod_updates();
        if let Some(lists) = &mut self.moddb_lists {
            lists.tags.poll();
            lists.game_versions.poll();
        }
        if let Some(search) = &mut self.mod_search {
            search.result.poll();
        }
        self.mod_details.values_mut().for_each(Fetch::poll);
        self.poll_mod_downloads();
        if self
            .last_running_scan
            .is_none_or(|scan| scan.elapsed() >= RUNNING_SCAN_INTERVAL)
        {
            self.scan_running();
        }
        let Some(task) = &mut self.install_task else {
            return;
        };
        let was_loading = task.result.is_loading();
        task.result.poll();
        if !was_loading || task.result.is_loading() {
            return;
        }
        // the task ended: success, failure or cancel, its folder is final now
        match task.result {
            Fetch::Loaded(()) => {
                self.selected_install = Some(task.id.clone());
                self.install_task = None;
            }
            // nothing to show for a cancelled task, it already cleaned up
            Fetch::Failed(_) if task.is_cancelled() => self.install_task = None,
            _ => {}
        }
        self.installs = load_installs(&self.cwd);
        self.cache_size = get_folder_size(&cache_dir());
    }

    /// Starts a ModDB search, the old one is dropped. Filter lists load again if they failed.
    fn search_moddb(&mut self, versions: Vec<String>) {
        if self.moddb_lists.as_ref().is_none_or(ModDbLists::has_failed) {
            self.moddb_lists = Some(ModDbLists {
                tags: Fetch::spawn("moddb tags", tags()),
                game_versions: Fetch::spawn("moddb game versions", game_versions()),
            });
        }
        let query = ModQuery {
            game_versions: versions.clone(),
            ..ModQuery::default()
        };
        self.mod_search = Some(ModSearch {
            game_versions: versions,
            started: Instant::now(),
            result: Fetch::spawn("moddb mods", async move { search_mods(&query).await }),
        });
    }

    /// Downloads the release next to the instance's mods, then installs it from there.
    /// The partial file is named by its file id, the mod list ignores it.
    fn download_mod(&mut self, instance_id: String, mod_id: i64, release: Release) {
        let Some(instance) = self.instances.get(&instance_id) else {
            return;
        };
        let key = (instance_id, mod_id);
        if self.mod_downloads.contains_key(&key) {
            return;
        }
        let dir = instance.mods_path();
        let file_name = release.file_name.clone();
        let result = Fetch::spawn_blocking("download mod", move || -> Result<_, Box<dyn Error>> {
            std::fs::create_dir_all(&dir)?;
            let download = dir.join(format!("{}{PARTIAL_SUFFIX}", release.file_id));
            let installed = download_file(&release.url, &download)
                .map_err(Box::<dyn Error>::from)
                .and_then(|()| Ok(install_archive(&download, &dir, &release.file_name)?));
            if installed.is_err()
                && download.exists()
                && let Err(e) = std::fs::remove_file(&download)
            {
                log::warn!("removing {} failed: {e}", download.display());
            }
            installed
        });
        self.mod_downloads
            .insert(key, ModDownload { file_name, result });
    }

    /// Reloads the mods of instances whose download ended, failures go to the status bar.
    fn poll_mod_downloads(&mut self) {
        self.mod_downloads
            .values_mut()
            .for_each(|download| download.result.poll());
        let finished: Vec<_> = self
            .mod_downloads
            .extract_if(|_, download| !download.result.is_loading())
            .collect();
        finished
            .into_iter()
            .for_each(|((instance_id, _), download)| {
                match download.result {
                    Fetch::Loaded(path) => log::info!("installed {}", path.display()),
                    Fetch::Failed(e) => self.report_error(format!(
                        "installing {} into `{instance_id}` failed: {e}",
                        download.file_name
                    )),
                    Fetch::Loading(_) => {}
                }
                // also after a failure, an old version may be removed already
                if let Some(instance) = self.instances.get_mut(&instance_id) {
                    instance.reload_mods();
                }
            });
    }

    /// Update check of the active instance, `None` before it started.
    pub fn active_mod_updates(&self) -> Option<&ModUpdates> {
        self.mod_updates
            .get(self.settings.active_instance.as_ref()?)
    }

    /// The active instance has a game version and mods with id and version.
    pub fn can_check_mod_updates(&self) -> bool {
        self.mod_update_key().is_some()
    }

    fn mod_update_key(&self) -> Option<ModUpdateKey> {
        self.active().and_then(|instance| {
            let game_version = super::components::game_version(self.install_of(instance)?)?;
            let specs: Vec<ModSpec> = instance
                .mods
                .iter()
                .filter_map(|m| {
                    let info = m.info.as_ref().ok()?;
                    Some(ModSpec {
                        id: info.mod_id.clone()?,
                        version: Some(info.version.clone()?),
                    })
                })
                .collect();
            (!specs.is_empty()).then(|| ModUpdateKey {
                game_version: game_version.to_string(),
                specs,
            })
        })
    }

    /// Checks the active instance once, again only if its game version or mods changed.
    fn check_mod_updates(&mut self) {
        self.mod_updates
            .values_mut()
            .for_each(|updates| updates.result.poll());
        let Some((id, key)) = self
            .settings
            .active_instance
            .clone()
            .zip(self.mod_update_key())
        else {
            return;
        };
        if self
            .mod_updates
            .get(&id)
            .is_some_and(|updates| updates.key == key)
        {
            return;
        }
        let ModUpdateKey {
            game_version,
            specs,
            ..
        } = key.clone();
        let result = Fetch::spawn("mod updates", async move {
            let infos = install_information(&specs, Some(&game_version)).await?;
            Ok::<_, ModDbError>(
                infos
                    .into_iter()
                    .filter_map(|(id, info)| Some((id, info.recommended_upgrade?)))
                    .collect(),
            )
        });
        self.mod_updates.insert(id, ModUpdates { key, result });
    }

    fn download_install(&mut self, id: String, version: String) {
        let info = match &self.versions {
            // the unstable list also contains all stable versions
            Fetch::Loaded(downloads) => downloads.get_info(true, &version, crate::PLATFORM),
            _ => None,
        };
        self.spawn_install(
            id,
            Some(version),
            InstallStage::Downloading,
            move |cancel, tx| {
                let info = info.ok_or("version not available for this platform")?;
                Ok(download_vs(&info, cancel, |stage, progress| {
                    let stage = match stage {
                        DownloadStage::Verifying => InstallStage::Verifying,
                        DownloadStage::Downloading => InstallStage::Downloading,
                    };
                    tx.send_replace((stage, progress));
                })?)
            },
        );
    }

    fn unpack_install(&mut self, id: String, archive: PathBuf) {
        let version = archive_version(&archive).map(String::from);
        self.spawn_install(id, version, InstallStage::Unpacking, |_, _| Ok(archive));
    }

    /// Unpacks the archive `obtain` returns into a new install folder, removed again on failure.
    fn spawn_install(
        &mut self,
        id: String,
        version: Option<String>,
        first_stage: InstallStage,
        obtain: impl FnOnce(
            &AtomicBool,
            &watch::Sender<(InstallStage, Progress)>,
        ) -> Result<PathBuf, Box<dyn Error>>
        + Send
        + 'static,
    ) {
        let install = Install::create(&self.cwd, id, version);
        let cancel = Arc::new(AtomicBool::new(false));
        let task_cancel = Arc::clone(&cancel);
        let (tx, rx) = watch::channel((first_stage, Progress::default()));
        let path = install.path.clone();
        let result = Fetch::spawn_blocking("install", move || -> Result<(), Box<dyn Error>> {
            // only an install folder created by this task is removed on failure
            if path.exists() {
                return Err(format!("install folder {} already exists", path.display()).into());
            }
            let installed = obtain(&task_cancel, &tx).and_then(|archive| {
                unpack_vs(&archive, &path, &task_cancel, |progress| {
                    tx.send_replace((InstallStage::Unpacking, progress));
                })
                .map_err(Box::<dyn Error>::from)
            });
            // a failed cleanup is added to the error, the form shows it
            installed.map_err(
                |e| match path.exists().then(|| std::fs::remove_dir_all(&path)) {
                    Some(Err(cleanup)) => format!(
                        "{e}, removing unfinished {} failed: {cleanup}",
                        path.display()
                    )
                    .into(),
                    _ => e,
                },
            )
        });
        self.install_task = Some(InstallTask {
            id: install.id,
            progress: rx,
            result,
            cancel,
        });
    }

    /// Creates the instance folder with its config and `Mods`, returns the new id.
    pub fn create_instance(&mut self, name: String, install_id: Option<String>) -> Option<String> {
        let mut instance = Instance::create(&self.cwd, name, install_id);
        // never take over an existing folder, it may not be loaded (bad name, not a dir)
        if instance.path.exists() {
            self.report_error(format!(
                "instance folder {} already exists",
                instance.path.display()
            ));
            return None;
        }
        if let Err(e) = instance.save() {
            self.report_error(format!("creating instance `{}` failed: {e}", instance.id));
            return None;
        }
        // the instance is usable without it, the Mods button creates it later
        if let Err(e) = std::fs::create_dir(instance.mods_path()) {
            self.report_error(format!(
                "creating the Mods folder of `{}` failed: {e}",
                instance.id
            ));
        }
        log::info!("created instance `{}`: {}", instance.id, instance.name);
        instance.reload();
        let id = instance.id.clone();
        self.instances.insert(id.clone(), instance);
        Some(id)
    }

    /// Edits the instance's `clientsettings.json`, read fresh so no change of the game is lost.
    /// `edit` gets the settings and the instance Mods folder.
    fn edit_client_settings(
        &mut self,
        id: &str,
        edit: impl FnOnce(&mut ClientSettings, &Path) -> Result<(), ClientSettingsError>,
    ) {
        // the game overwrites the file when it exits
        if self.is_running(id) {
            self.report_error(format!("`{id}` is running, close the game first"));
            return;
        }
        let Some(instance) = self.instances.get_mut(id) else {
            return;
        };
        let saved = ClientSettings::load(&instance.path).and_then(|mut settings| {
            edit(&mut settings, &instance.mods_path())?;
            settings.save(&instance.path)
        });
        instance.client = ClientFile::load(&instance.path);
        match saved {
            Ok(()) => log::info!("saved game settings of `{id}`"),
            Err(e) => self.report_error(format!("saving game settings of `{id}` failed: {e}")),
        }
    }

    /// Deletes the instance folder with saves, mods and settings.
    fn delete_instance(&mut self, id: &str) {
        // the game keeps files open, the delete would stop halfway
        if self.is_running(id) {
            self.report_error(format!("`{id}` is running, close the game first"));
            return;
        }
        let Some(instance) = self.instances.get(id) else {
            return;
        };
        match std::fs::remove_dir_all(&instance.path) {
            Ok(()) => log::info!("deleted instance `{id}`"),
            Err(e) => self.report_error(format!("deleting instance `{id}` failed: {e}")),
        }
        self.instances = load_instances(&self.cwd);
        // a new instance with the same name must not become active
        if self.active().is_none() {
            self.settings.active_instance = None;
        }
    }

    /// Stops a running install task, its result arrives once cleanup is done.
    pub fn cancel_install(&self) {
        if let Some(task) = &self.install_task {
            task.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Logs `message` and shows it in the status bar.
    pub fn report_error(&mut self, message: String) {
        log::error!("{message}");
        if self.errors.len() >= MAX_ERRORS {
            self.errors.remove(0);
        }
        self.errors.push(ErrorEntry {
            time: chrono::Local::now(),
            message,
        });
    }

    fn launch(&mut self, id: &str) {
        // two games on one data folder would overwrite each other's files
        if self.is_running(id) {
            self.report_error(format!("`{id}` is already running"));
            return;
        }
        let result = self
            .instances
            .get(id)
            .and_then(|instance| Some((instance, self.install_of(instance)?)))
            .ok_or_else(|| io::Error::other("missing instance or install"))
            .and_then(|(instance, install)| launch_game(&install.path, &instance.path));
        match result {
            Ok(pid) => {
                log::info!("launched `{id}` (pid {pid})");
                // until the next scan sees the process
                self.running.insert(id.to_string());
            }
            Err(e) => self.report_error(format!("launching `{id}` failed: {e}")),
        }
    }

    pub fn reload(&mut self) {
        self.installs = load_installs(&self.cwd);
        self.instances = load_instances(&self.cwd);
        self.cache_size = get_folder_size(&cache_dir());
    }

    pub fn active(&self) -> Option<&Instance> {
        self.settings
            .active_instance
            .as_ref()
            .and_then(|id| self.instances.get(id))
    }

    /// Selected instance, `None` while `visible` hides it.
    /// Without a selection: the active one, then the first by name, both only if visible.
    pub fn selected_instance(&self, visible: impl Fn(&Instance) -> bool) -> Option<&Instance> {
        match self
            .selected_instance
            .as_ref()
            .and_then(|id| self.instances.get(id))
        {
            Some(instance) => Some(instance).filter(|instance| visible(instance)),
            None => self
                .active()
                .filter(|instance| visible(instance))
                .or_else(|| {
                    self.instances
                        .values()
                        .filter(|instance| visible(instance))
                        .min_by(|a, b| cmp_names(&a.name, &b.name))
                }),
        }
    }

    /// Selected install, `None` while `visible` hides it.
    /// Without a selection: the first visible by id.
    pub fn selected_install(&self, visible: impl Fn(&Install) -> bool) -> Option<&Install> {
        match self
            .selected_install
            .as_ref()
            .and_then(|id| self.installs.get(id))
        {
            Some(install) => Some(install).filter(|install| visible(install)),
            None => self
                .installs
                .values()
                .filter(|install| visible(install))
                .min_by(|a, b| cmp_names(&a.id, &b.id)),
        }
    }

    pub fn install_of(&self, instance: &Instance) -> Option<&Install> {
        instance
            .install_id
            .as_ref()
            .and_then(|id| self.installs.get(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::client_settings::FILE_NAME;
    use log::LevelFilter;

    type TestResult = Result<(), Box<dyn Error>>;

    fn test_state(cwd: &Path) -> AppState {
        AppState {
            cwd: cwd.to_owned(),
            settings: load_settings(cwd),
            installs: Installs::new(),
            instances: Instances::new(),
            news: NewsFeed::Loaded(Vec::new()),
            versions: Fetch::Loaded(Downloads::default()),
            install_task: None,
            mod_updates: HashMap::new(),
            moddb_lists: None,
            mod_search: None,
            mod_details: HashMap::new(),
            mod_downloads: HashMap::new(),
            errors: Vec::new(),
            cache_size: None,
            selected_install: None,
            selected_instance: None,
            running: HashSet::new(),
            game_monitor: None,
            last_running_scan: None,
        }
    }

    #[test]
    fn newer_version_compares_semver() {
        let updates = ModUpdates {
            key: ModUpdateKey {
                game_version: String::new(),
                specs: Vec::new(),
            },
            result: Fetch::Loaded(HashMap::from([
                ("a".to_string(), "2.0.0".to_string()),
                ("b".to_string(), "1.0.0-rc.1".to_string()),
                ("c".to_string(), "v2".to_string()),
            ])),
        };
        assert_eq!(updates.newer_version("a", "1.13.0"), Some("2.0.0"));
        assert_eq!(updates.newer_version("a", "2.0.0"), None);
        // another installed copy may be newer than the offered one
        assert_eq!(updates.newer_version("a", "2.1.0"), None);
        assert_eq!(updates.newer_version("b", "1.0.0"), None);
        assert_eq!(updates.newer_version("c", "v1"), Some("v2"));
        assert_eq!(updates.newer_version("missing", "1.0.0"), None);
    }

    #[test]
    fn invalid_settings_fields_fall_back_alone() -> TestResult {
        let json = r#"{
            theme: "Purple",
            active_instance: "keep-me",
            log_level: "Debug",
            ui: { layout: { surfaces: "nope" }, window_size: [900, 600], window_maximized: true,
                zoom: "big" },
        }"#;
        let settings: Settings<UiSettings> = json5::from_str(json)?;
        assert_eq!(settings.theme, Theme::default());
        assert_eq!(settings.active_instance.as_deref(), Some("keep-me"));
        assert_eq!(settings.log_level, LevelFilter::Debug);
        assert_eq!(settings.ui.window_size, Some([900.0, 600.0]));
        assert!(settings.ui.window_maximized);
        assert_eq!(settings.ui.zoom, None);
        assert_eq!(settings.ui.layout.iter_all_tabs().count(), TABS.len());
        Ok(())
    }

    #[test]
    fn saved_settings_load_unchanged() -> TestResult {
        let mut saved: Settings<UiSettings> = json5::from_str("{}")?;
        saved.theme = Theme::Dark;
        saved.active_instance = Some("a".to_string());
        let loaded: Settings<UiSettings> = json5::from_str(&json5::to_string(&saved)?)?;
        assert_eq!(loaded.theme, Theme::Dark);
        assert_eq!(loaded.active_instance.as_deref(), Some("a"));
        assert_eq!(loaded.ui.layout.iter_all_tabs().count(), TABS.len());
        Ok(())
    }

    #[test]
    fn new_tabs_added_to_saved_layout() -> TestResult {
        let mut saved: Settings<UiSettings> = json5::from_str("{}")?;
        saved.ui.layout = DockState::new(vec![Tab::Settings, Tab::Instances]);
        let loaded: Settings<UiSettings> = json5::from_str(&json5::to_string(&saved)?)?;
        let tabs: Vec<Tab> = loaded
            .ui
            .layout
            .iter_all_tabs()
            .map(|(_, tab)| *tab)
            .collect();
        assert_eq!(tabs[..2], [Tab::Settings, Tab::Instances]);
        assert!(TABS.iter().all(|tab| tabs.contains(tab)));
        assert_eq!(tabs.len(), TABS.len());
        Ok(())
    }

    #[test]
    fn selection_falls_back_to_active_then_first_by_name() -> TestResult {
        let cwd = tempfile::tempdir()?;
        let mut state = test_state(cwd.path());
        ["beta", "Alpha", "gamma"].into_iter().for_each(|name| {
            let instance = Instance::create(cwd.path(), name.to_string(), None);
            state.instances.insert(instance.id.clone(), instance);
        });
        let selected = |state: &AppState, hidden: &str| {
            state
                .selected_instance(|instance| instance.id != hidden)
                .map(|instance| instance.id.clone())
        };
        assert_eq!(selected(&state, "").as_deref(), Some("Alpha"));
        state.apply(Action::SetActiveInstance("gamma".to_string()));
        assert_eq!(selected(&state, "").as_deref(), Some("gamma"));
        assert_eq!(selected(&state, "gamma").as_deref(), Some("Alpha"));
        // a hidden selection shows nothing instead of another instance
        state.apply(Action::SelectInstance("beta".to_string()));
        assert_eq!(selected(&state, "beta"), None);
        Ok(())
    }

    #[test]
    fn create_instance_never_takes_over_a_folder() -> TestResult {
        let cwd = tempfile::tempdir()?;
        let mut state = test_state(cwd.path());
        let id = state.create_instance("World".to_string(), None);
        let instance = id.as_ref().and_then(|id| state.instances.get(id));
        assert!(instance.is_some_and(|instance| instance.mods_path().is_dir()));
        assert!(state.errors.is_empty());

        assert_eq!(state.create_instance("World".to_string(), None), None);
        assert_eq!(state.instances.len(), 1);
        assert_eq!(state.errors.len(), 1);
        Ok(())
    }

    #[test]
    fn running_instance_is_not_changed() -> TestResult {
        let cwd = tempfile::tempdir()?;
        let mut state = test_state(cwd.path());
        let id = state
            .create_instance("World".to_string(), None)
            .ok_or("instance not created")?;
        let client_path = state.instances[&id].path.join(FILE_NAME);
        std::fs::write(&client_path, "{}")?;
        state.running.insert(id.clone());

        state.apply(Action::SetModEnabled {
            id: id.clone(),
            mod_id: "a".to_string(),
            version: "1.0.0".to_string(),
            enabled: false,
        });
        state.apply(Action::DeleteInstance(id.clone()));
        assert_eq!(std::fs::read_to_string(&client_path)?, "{}");
        assert_eq!(state.errors.len(), 2);

        state.running.clear();
        state.apply(Action::SetActiveInstance(id.clone()));
        state.apply(Action::DeleteInstance(id));
        assert!(!client_path.exists());
        // a new instance with the same name must not become active
        assert_eq!(state.settings.active_instance, None);
        Ok(())
    }
}
