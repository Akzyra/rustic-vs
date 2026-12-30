//! Client for the official ModDB API.
//!
//! Docs: <https://github.com/anegostudios/vsmoddb#vs-mod-db-api-docs>
//!
//! v1 responses carry a `statuscode` string and answer HTTP 200 even when it is "404".
//! v2 uses HTTP status codes. `/api/mods` has no paging, the unfiltered list is ~5 MB.

use chrono::{DateTime, NaiveDateTime, Utc};
use indexmap::IndexMap;
use reqwest::Url;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use thiserror::Error;

const SITE_URL: &str = "https://mods.vintagestory.at";
const API_URL: &str = "https://mods.vintagestory.at/api";
const STATUS_OK: &str = "200";
const STATUS_NOT_FOUND: &str = "404";
/// format of v1 dates, in UTC
const DATE_FORMAT: &str = "%Y-%m-%d %H:%M:%S";
/// separates mod id and version in an install-information spec
const SPEC_VERSION_SEPARATOR: char = '@';

#[derive(Error, Debug)]
pub enum ModDbError {
    #[error("request failed: {0}")]
    Request(#[from] reqwest::Error),

    #[error("invalid url: {0}")]
    Url(#[from] url::ParseError),

    #[error("unexpected response: {0}")]
    Parse(#[from] serde_json::Error),

    #[error("not found")]
    NotFound,

    #[error("api returned status {0}")]
    Status(String),

    #[error("file operation failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Mod tag or game version, both share the format.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Tag {
    #[serde(rename = "tagid")]
    pub id: i64,
    pub name: String,
    /// `#RRGGBBAA`
    pub color: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModSide {
    Both,
    Client,
    Server,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModType {
    Mod,
    ExternalTool,
    Other,
    #[serde(other)]
    Unknown,
}

/// Entry of the mod list.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ModSummary {
    /// numeric id for [`mod_details`]
    #[serde(rename = "modid")]
    pub id: i64,
    #[serde(rename = "assetid")]
    pub asset_id: i64,
    pub name: String,
    #[serde(default)]
    pub summary: Option<String>,
    /// ids from the modinfo of all releases
    #[serde(rename = "modidstrs", default)]
    pub mod_ids: Vec<String>,
    pub author: String,
    /// path below [`SITE_URL`] of the mod page
    #[serde(rename = "urlalias", default)]
    pub url_alias: Option<String>,
    pub side: ModSide,
    #[serde(rename = "type")]
    pub kind: ModType,
    #[serde(default)]
    pub logo: Option<String>,
    #[serde(default, deserialize_with = "without_nulls")]
    pub tags: Vec<String>,
    pub downloads: u64,
    pub follows: u64,
    pub comments: u64,
    #[serde(rename = "trendingpoints")]
    pub trending_points: i64,
    #[serde(rename = "lastreleased", default, deserialize_with = "date_or_none")]
    pub last_released: Option<DateTime<Utc>>,
}

impl ModSummary {
    pub fn page_url(&self) -> String {
        page_url(self.asset_id, self.url_alias.as_deref())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ModDetails {
    #[serde(rename = "modid")]
    pub id: i64,
    #[serde(rename = "assetid")]
    pub asset_id: i64,
    pub name: String,
    /// description as HTML
    #[serde(default)]
    pub text: String,
    pub author: String,
    #[serde(rename = "urlalias", default)]
    pub url_alias: Option<String>,
    pub side: ModSide,
    #[serde(rename = "type")]
    pub kind: ModType,
    #[serde(rename = "logofile", default)]
    pub logo: Option<String>,
    #[serde(rename = "homepageurl", default, deserialize_with = "empty_as_none")]
    pub homepage_url: Option<String>,
    #[serde(rename = "sourcecodeurl", default, deserialize_with = "empty_as_none")]
    pub source_code_url: Option<String>,
    #[serde(
        rename = "issuetrackerurl",
        default,
        deserialize_with = "empty_as_none"
    )]
    pub issue_tracker_url: Option<String>,
    #[serde(rename = "wikiurl", default, deserialize_with = "empty_as_none")]
    pub wiki_url: Option<String>,
    #[serde(
        rename = "trailervideourl",
        default,
        deserialize_with = "empty_as_none"
    )]
    pub trailer_video_url: Option<String>,
    #[serde(default, deserialize_with = "without_nulls")]
    pub tags: Vec<String>,
    pub downloads: u64,
    pub follows: u64,
    pub comments: u64,
    #[serde(rename = "trendingpoints")]
    pub trending_points: i64,
    #[serde(default, deserialize_with = "date_or_none")]
    pub created: Option<DateTime<Utc>>,
    #[serde(rename = "lastreleased", default, deserialize_with = "date_or_none")]
    pub last_released: Option<DateTime<Utc>>,
    #[serde(rename = "lastmodified", default, deserialize_with = "date_or_none")]
    pub last_modified: Option<DateTime<Utc>>,
    /// highest mod version first, like the ModDB page, see [`releases_by_version`]
    #[serde(default, deserialize_with = "releases_by_version")]
    pub releases: Vec<Release>,
    #[serde(default)]
    pub screenshots: Vec<Screenshot>,
}

impl ModDetails {
    pub fn page_url(&self) -> String {
        page_url(self.asset_id, self.url_alias.as_deref())
    }

    /// Index of the release to suggest for `game_version`: the highest version that lists it,
    /// then the highest for its minor version, then the highest. `None` without releases.
    pub fn suggested_release(&self, game_version: Option<&str>) -> Option<usize> {
        let newest = (!self.releases.is_empty()).then_some(0);
        let Some(game_version) = game_version else {
            return newest;
        };
        let minor = minor_version(game_version);
        self.releases
            .iter()
            .position(|release| release.supports(game_version))
            .or_else(|| {
                self.releases.iter().position(|release| {
                    minor.is_some()
                        && release
                            .game_versions
                            .iter()
                            .any(|version| minor_version(version) == minor)
                })
            })
            .or(newest)
    }
}

impl ModDetails {
    /// A release has this modinfo id, compared like the game does, ignoring case.
    pub fn has_mod_id(&self, mod_id: &str) -> bool {
        self.releases.iter().any(|release| {
            release
                .mod_id
                .as_deref()
                .is_some_and(|id| id.eq_ignore_ascii_case(mod_id))
        })
    }
}

impl Release {
    /// Is mod version `version`, by semver if both parse, `1.2` is `1.2.0`.
    pub fn is_version(&self, version: &str) -> bool {
        self.version
            .as_deref()
            .is_some_and(|own| match (mod_version(own), mod_version(version)) {
                (Some(own), Some(other)) => own == other,
                _ => own.trim() == version.trim(),
            })
    }

    /// Lists `game_version` as compatible.
    pub fn supports(&self, game_version: &str) -> bool {
        self.game_versions
            .iter()
            .any(|version| version == game_version)
    }
}

/// Releases by mod version, highest first. Authors upload fixes for older versions later,
/// so the upload order of the API is not the version order. Versions that do not parse go
/// last, in upload order.
fn releases_by_version<'de, D>(deserializer: D) -> Result<Vec<Release>, D::Error>
where
    D: Deserializer<'de>,
{
    let mut releases = Vec::<Release>::deserialize(deserializer)?;
    releases.sort_by_cached_key(|release| {
        std::cmp::Reverse(release.version.as_deref().and_then(mod_version))
    });
    Ok(releases)
}

/// Semver of a mod version, also with a `v` prefix or only major and minor like `1.2`.
fn mod_version(version: &str) -> Option<semver::Version> {
    let version = version.trim().trim_start_matches(['v', 'V']);
    semver::Version::parse(version)
        .or_else(|_| semver::Version::parse(&format!("{version}.0")))
        .ok()
}

/// Major and minor of a semver game version, like `1.22` of `1.22.8`.
fn minor_version(version: &str) -> Option<(u64, u64)> {
    semver::Version::parse(version)
        .ok()
        .map(|version| (version.major, version.minor))
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Release {
    #[serde(rename = "releaseid")]
    pub id: i64,
    #[serde(rename = "fileid")]
    pub file_id: i64,
    /// absolute download url
    #[serde(rename = "mainfile")]
    pub url: String,
    #[serde(rename = "filename")]
    pub file_name: String,
    /// modinfo id, missing on old releases
    #[serde(rename = "modidstr", default)]
    pub mod_id: Option<String>,
    #[serde(rename = "modversion", default)]
    pub version: Option<String>,
    #[serde(rename = "tags", default, deserialize_with = "without_nulls")]
    pub game_versions: Vec<String>,
    pub downloads: u64,
    #[serde(default, deserialize_with = "date_or_none")]
    pub created: Option<DateTime<Utc>>,
    /// HTML
    #[serde(default)]
    pub changelog: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Screenshot {
    #[serde(rename = "fileid")]
    pub file_id: i64,
    #[serde(rename = "mainfile")]
    pub url: String,
    #[serde(rename = "thumbnailfilename", default)]
    pub thumbnail_url: Option<String>,
    #[serde(rename = "filename")]
    pub file_name: String,
    #[serde(default, deserialize_with = "date_or_none")]
    pub created: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OrderBy {
    #[default]
    Created,
    LastReleased,
    Downloads,
    Follows,
    Comments,
    TrendingPoints,
}

impl OrderBy {
    fn as_param(self) -> &'static str {
        match self {
            Self::Created => "asset.created",
            Self::LastReleased => "lastreleased",
            Self::Downloads => "downloads",
            Self::Follows => "follows",
            Self::Comments => "comments",
            Self::TrendingPoints => "trendingpoints",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OrderDirection {
    #[default]
    Desc,
    Asc,
}

impl OrderDirection {
    fn as_param(self) -> &'static str {
        match self {
            Self::Desc => "desc",
            Self::Asc => "asc",
        }
    }
}

/// Filter of [`search_mods`], the default lists all mods.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModQuery {
    /// matches title and description, loosely
    pub text: Option<String>,
    /// all must match
    pub tag_ids: Vec<i64>,
    /// version names like `1.21.6`, any must match
    pub game_versions: Vec<String>,
    pub order_by: OrderBy,
    pub order_direction: OrderDirection,
}

impl ModQuery {
    fn params(&self) -> Vec<(&'static str, String)> {
        self.text
            .iter()
            .filter(|text| !text.is_empty())
            .map(|text| ("text", text.clone()))
            .chain(self.tag_ids.iter().map(|id| ("tagids[]", id.to_string())))
            .chain(
                self.game_versions
                    .iter()
                    .map(|version| ("gameversions[]", version.clone())),
            )
            .chain([
                ("orderby", self.order_by.as_param().to_string()),
                (
                    "orderdirection",
                    self.order_direction.as_param().to_string(),
                ),
            ])
            .collect()
    }
}

/// Mod to resolve with [`install_information`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModSpec {
    /// modinfo id
    pub id: String,
    /// `None` picks the newest release for the game version
    pub version: Option<String>,
}

impl ModSpec {
    fn to_param(&self) -> String {
        self.version.as_ref().map_or_else(
            || self.id.clone(),
            |version| format!("{}{SPEC_VERSION_SEPARATOR}{version}", self.id),
        )
    }
}

/// Error codes of [`install_information`], loosely based on HTTP codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallError {
    MalformedSpec,
    /// neither version nor game version given
    MissingVersion,
    NotAllowedHosted,
    CannotIgnoreRetraction,
    NotFound,
    Retracted,
    ForceRetracted,
    Unknown(u16),
}

impl From<u16> for InstallError {
    fn from(code: u16) -> Self {
        match code {
            4001 => Self::MalformedSpec,
            4002 => Self::MissingVersion,
            4031 => Self::NotAllowedHosted,
            4032 => Self::CannotIgnoreRetraction,
            // the docs list 4031 twice, the API answers 4041
            4041 => Self::NotFound,
            4101 => Self::Retracted,
            4102 => Self::ForceRetracted,
            other => Self::Unknown(other),
        }
    }
}

/// Resolved release of a [`ModSpec`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallInfo {
    #[serde(default)]
    pub file_name: Option<String>,
    /// relative to [`SITE_URL`], use [`InstallInfo::download_url`]
    #[serde(default)]
    pub file_url: Option<String>,
    /// selected version without a spec version, or a newer one for the game version
    #[serde(default)]
    pub recommended_upgrade: Option<String>,
    #[serde(default)]
    pub error_code: Option<u16>,
    #[serde(default)]
    pub retraction_reason: Option<String>,
}

impl InstallInfo {
    pub fn error(&self) -> Option<InstallError> {
        self.error_code.map(InstallError::from)
    }

    pub fn download_url(&self) -> Option<String> {
        self.file_url.as_deref().map(absolute_url)
    }
}

fn page_url(asset_id: i64, url_alias: Option<&str>) -> String {
    url_alias.map_or_else(
        || format!("{SITE_URL}/show/mod/{asset_id}"),
        |alias| format!("{SITE_URL}/{alias}"),
    )
}

fn absolute_url(path: &str) -> String {
    if path.starts_with("http") {
        path.to_string()
    } else {
        format!("{SITE_URL}{path}")
    }
}

fn date_or_none<'de, D>(deserializer: D) -> Result<Option<DateTime<Utc>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?
        .and_then(|text| NaiveDateTime::parse_from_str(&text, DATE_FORMAT).ok())
        .map(|date| date.and_utc()))
}

/// List of names, the API sometimes has `null` items, like the tags of a mod.
fn without_nulls<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<Vec<Option<String>>>::deserialize(deserializer)?
        .into_iter()
        .flatten()
        .flatten()
        .collect())
}

fn empty_as_none<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.filter(|text| !text.is_empty()))
}

/// Body of a v1 response, checked by its `statuscode` before parsing as `T`.
fn parse_v1<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, ModDbError> {
    #[derive(Deserialize)]
    struct Status {
        statuscode: String,
    }
    let Status { statuscode } = serde_json::from_slice(bytes)?;
    match statuscode.as_str() {
        STATUS_OK => Ok(serde_json::from_slice(bytes)?),
        STATUS_NOT_FOUND => Err(ModDbError::NotFound),
        _ => Err(ModDbError::Status(statuscode)),
    }
}

async fn get(url: Url) -> Result<reqwest::Response, ModDbError> {
    log::debug!("moddb GET {url}");
    Ok(crate::vs::api::client()?
        .get(url)
        .send()
        .await?
        .error_for_status()?)
}

async fn get_v1<T: DeserializeOwned>(url: Url) -> Result<T, ModDbError> {
    parse_v1(&get(url).await?.bytes().await?)
}

pub async fn tags() -> Result<Vec<Tag>, ModDbError> {
    #[derive(Deserialize)]
    struct Body {
        tags: Vec<Tag>,
    }
    Ok(get_v1::<Body>(Url::parse(&format!("{API_URL}/tags"))?)
        .await?
        .tags)
}

/// All game versions, oldest first.
pub async fn game_versions() -> Result<Vec<Tag>, ModDbError> {
    #[derive(Deserialize)]
    struct Body {
        gameversions: Vec<Tag>,
    }
    let url = Url::parse(&format!("{API_URL}/gameversions"))?;
    Ok(get_v1::<Body>(url).await?.gameversions)
}

pub async fn search_mods(query: &ModQuery) -> Result<Vec<ModSummary>, ModDbError> {
    #[derive(Deserialize)]
    struct Body {
        mods: Vec<ModSummary>,
    }
    let url = Url::parse_with_params(&format!("{API_URL}/mods"), query.params())?;
    Ok(get_v1::<Body>(url).await?.mods)
}

/// `id` is the numeric [`ModSummary::id`] or a modinfo id.
pub async fn mod_details(id: &str) -> Result<ModDetails, ModDbError> {
    #[derive(Deserialize)]
    struct Body {
        #[serde(rename = "mod")]
        details: ModDetails,
    }
    let mut url = Url::parse(&format!("{API_URL}/mod"))?;
    // push encodes the id, a typed `/` or `?` cannot change the request
    url.path_segments_mut()
        .map_err(|_| url::ParseError::RelativeUrlWithCannotBeABaseBase)?
        .push(id);
    Ok(get_v1::<Body>(url).await?.details)
}

/// Download info per modinfo id, the endpoint the game uses to install mods.
/// With `game_version`, specs without a version resolve to the newest compatible release,
/// and versioned specs get a `recommended_upgrade` if a newer compatible one exists.
/// Duplicate ids keep only the last spec.
pub async fn install_information(
    specs: &[ModSpec],
    game_version: Option<&str>,
) -> Result<IndexMap<String, InstallInfo>, ModDbError> {
    #[derive(Deserialize)]
    struct Body {
        data: IndexMap<String, InstallInfo>,
    }
    let ids = specs
        .iter()
        .map(ModSpec::to_param)
        .collect::<Vec<_>>()
        .join(",");
    let params = std::iter::once(("ids", ids)).chain(game_version.map(|gv| ("gv", gv.to_string())));
    let url = Url::parse_with_params(&format!("{API_URL}/v2/mods/install-information"), params)?;
    let bytes = get(url).await?.bytes().await?;
    Ok(serde_json::from_slice::<Body>(&bytes)?.data)
}

/// Downloads `url` to `path`, blocking, run it off the UI thread.
pub fn download_file(url: &str, path: &Path) -> Result<(), ModDbError> {
    log::info!("downloading {url} to {}", path.display());
    let client = reqwest::blocking::Client::builder()
        .user_agent(crate::USER_AGENT)
        .build()?;
    let mut response = client.get(url).send()?.error_for_status()?;
    let mut file = BufWriter::new(File::create(path)?);
    io::copy(&mut response, &mut file)?;
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const SUMMARY_JSON: &str = r#"{"modid":854,"assetid":4208,"downloads":46123,"follows":429,
        "trendingpoints":-1,"comments":217,"name":"Still Useful Stuff","summary":"x",
        "modidstrs":["usefulstuff17"],"author":"Stahl","urlalias":null,"side":"both",
        "type":"externaltool","logo":null,"tags":["Technology"],"lastreleased":"2026-11-13 15:58:28"}"#;

    const DETAILS_JSON: &str = r#"{"modid":890,"assetid":4405,"name":"Carry On","text":"<p>x</p>","author":"a",
        "urlalias":"carryon","logofile":null,"homepageurl":"","sourcecodeurl":"https://src",
        "downloads":1,"follows":2,"trendingpoints":0,"comments":3,"side":"both","type":"mod",
        "created":"2022-10-22 01:30:37","lastreleased":null,"tags":["QoL",null],"screenshots":[],
        "releases":[
            {"releaseid":2,"mainfile":"https://mods.vintagestory.at/download/2/b.zip",
             "filename":"b.zip","fileid":2,"downloads":1,"tags":["1.22.0"],
             "modidstr":"carryon","modversion":"2.0.0","created":"2026-12-28 10:19:14"},
            {"releaseid":1,"mainfile":"https://mods.vintagestory.at/download/1/a.zip",
             "filename":"a.zip","fileid":1,"downloads":1,"tags":["1.21.6","1.22.0"],
             "modidstr":null,"modversion":null,"created":"2026-01-01 00:00:00"}]}"#;

    #[test]
    fn summary_handles_nulls_and_dates() -> TestResult {
        let summary: ModSummary = serde_json::from_str(SUMMARY_JSON)?;
        assert_eq!(summary.url_alias, None);
        assert_eq!(summary.logo, None);
        assert_eq!(summary.kind, ModType::ExternalTool);
        assert_eq!(summary.trending_points, -1);
        assert_eq!(
            summary
                .last_released
                .map(|date| date.to_rfc3339())
                .as_deref(),
            Some("2026-11-13T15:58:28+00:00")
        );
        assert_eq!(summary.page_url(), format!("{SITE_URL}/show/mod/4208"));
        Ok(())
    }

    #[test]
    fn unknown_side_does_not_fail() -> TestResult {
        let summary: ModSummary =
            serde_json::from_str(&SUMMARY_JSON.replace(r#""side":"both""#, r#""side":"new""#))?;
        assert_eq!(summary.side, ModSide::Unknown);
        Ok(())
    }

    #[test]
    fn v1_status_is_checked() -> TestResult {
        #[derive(Debug, Deserialize)]
        struct Body {
            #[allow(dead_code)]
            tags: Vec<Tag>,
        }
        let not_found = parse_v1::<Body>(br#"{"statuscode":"404"}"#);
        assert!(matches!(not_found, Err(ModDbError::NotFound)));
        let failed = parse_v1::<Body>(br#"{"statuscode":"500"}"#);
        assert!(matches!(failed, Err(ModDbError::Status(code)) if code == "500"));
        let body: Body = parse_v1(
            br##"{"statuscode":"200","tags":[{"tagid":-281565171482623,"name":"1.21.6","color":"#CCCCCC"}]}"##,
        )?;
        assert_eq!(body.tags[0].id, -281565171482623);
        Ok(())
    }

    #[test]
    fn details_drop_empty_urls_and_pick_release() -> TestResult {
        let details: ModDetails = serde_json::from_str(DETAILS_JSON)?;
        assert_eq!(details.homepage_url, None);
        assert_eq!(details.tags, ["QoL"]);
        assert_eq!(details.source_code_url.as_deref(), Some("https://src"));
        assert_eq!(details.page_url(), format!("{SITE_URL}/carryon"));
        let suggested = |gv: Option<&str>| {
            details
                .suggested_release(gv)
                .map(|index| details.releases[index].id)
        };
        assert_eq!(suggested(Some("1.22.0")), Some(2));
        assert_eq!(suggested(Some("1.21.6")), Some(1));
        // same minor version, then the newest
        assert_eq!(suggested(Some("1.21.9")), Some(1));
        assert_eq!(suggested(Some("1.0.0")), Some(2));
        assert_eq!(suggested(None), Some(2));
        assert!(details.releases[1].supports("1.21.6"));
        assert!(details.has_mod_id("CarryOn"));
        assert!(!details.has_mod_id("other"));
        assert!(details.releases[0].is_version("v2.0"));
        assert!(!details.releases[0].is_version("2.0.1"));
        // without a version it is never installed
        assert!(!details.releases[1].is_version(""));
        Ok(())
    }

    #[test]
    fn releases_sort_by_mod_version() -> TestResult {
        let release = |id: i64, version: Option<&str>| {
            serde_json::json!({"releaseid": id, "mainfile": "", "filename": "", "fileid": id,
                "downloads": 0, "modversion": version})
        };
        // upload order: a fix for 1.x after 2.0.0
        let releases = serde_json::json!([
            release(1, Some("1.4.1")),
            release(2, Some("2.0.0")),
            release(3, None),
            release(4, Some("v2.0.0-rc.1")),
            release(5, Some("1.10")),
        ]);
        let mut body = DETAILS_JSON.parse::<serde_json::Value>()?;
        body["releases"] = releases;
        let details: ModDetails = serde_json::from_value(body)?;
        let ids: Vec<i64> = details.releases.iter().map(|release| release.id).collect();
        assert_eq!(ids, [2, 4, 5, 1, 3]);
        Ok(())
    }

    #[test]
    fn install_info_maps_errors_and_urls() -> TestResult {
        let infos: IndexMap<String, InstallInfo> = serde_json::from_str(
            r#"{"carryon":{"fileName":"a.zip","fileUrl":"\/download\/85814\/a.zip","recommendedUpgrade":"1.13.0"},
                "gone":{"errorCode":4101,"retractionReason":"broken"},
                "nope":{"errorCode":4041}}"#,
        )?;
        assert_eq!(
            infos["carryon"].download_url().as_deref(),
            Some("https://mods.vintagestory.at/download/85814/a.zip")
        );
        assert_eq!(infos["carryon"].error(), None);
        assert_eq!(infos["gone"].error(), Some(InstallError::Retracted));
        assert_eq!(infos["nope"].error(), Some(InstallError::NotFound));
        Ok(())
    }

    #[test]
    fn query_params_skip_empty_text() {
        let query = ModQuery {
            text: Some(String::new()),
            tag_ids: vec![7, 8],
            game_versions: vec!["1.21.6".into()],
            order_by: OrderBy::Downloads,
            ..Default::default()
        };
        assert_eq!(
            query.params(),
            vec![
                ("tagids[]", "7".to_string()),
                ("tagids[]", "8".to_string()),
                ("gameversions[]", "1.21.6".to_string()),
                ("orderby", "downloads".to_string()),
                ("orderdirection", "desc".to_string()),
            ]
        );
    }

    /// against the live API: `cargo test moddb -- --ignored`
    #[tokio::test]
    #[ignore = "network"]
    async fn live_api_parses() -> TestResult {
        assert!(!tags().await?.is_empty());
        assert!(!game_versions().await?.is_empty());
        assert!(!search_mods(&ModQuery::default()).await?.is_empty());
        let details = mod_details("carryon").await?;
        assert!(!details.releases.is_empty());
        assert!(matches!(
            mod_details("does/not?exist").await,
            Err(ModDbError::NotFound)
        ));
        let spec = ModSpec {
            id: "carryon".into(),
            version: None,
        };
        let infos = install_information(&[spec], Some("1.21.6")).await?;
        assert!(infos["carryon"].download_url().is_some());
        Ok(())
    }

    #[test]
    fn spec_param_appends_version() {
        let spec = |version: Option<&str>| ModSpec {
            id: "carryon".into(),
            version: version.map(String::from),
        };
        assert_eq!(spec(None).to_param(), "carryon");
        assert_eq!(spec(Some("1.13.0")).to_param(), "carryon@1.13.0");
    }
}
