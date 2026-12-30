use chrono::{DateTime, Local};
use indexmap::IndexMap;
use json5::from_str;
use log;
use rss::Channel;
use serde::Deserialize;
use std::collections::HashMap;
use std::error::Error;

const RSS_URL: &str = "https://www.vintagestory.at/blog.html/?rss=1";
const STABLE_URL: &str = "https://api.vintagestory.at/stable.json";
const UNSTABLE_URL: &str = "https://api.vintagestory.at/stable-unstable.json";

pub(crate) fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::ClientBuilder::new()
        .user_agent(crate::USER_AGENT)
        .build()
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DownloadInfoUrls {
    pub cdn: String,
    pub local: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DownloadInfo {
    pub filename: String,
    pub filesize: String,
    pub md5: String,
    pub urls: DownloadInfoUrls,
    #[serde(default)]
    pub latest: i32,
}

#[derive(PartialEq, Eq, Hash, Debug, Clone, Deserialize)]
pub enum DownloadPlatform {
    #[serde(rename = "linux")]
    Linux,
    #[serde(rename = "windows")]
    Windows,
    #[serde(rename = "windowsupdate")]
    WindowsUpdate,
    #[serde(rename = "linuxserver", alias = "server")]
    LinuxServer,
    #[serde(rename = "linuxserverarm")]
    LinuxServerArm,
    #[serde(rename = "windowsserver")]
    WindowsServer,
    #[serde(rename = "mac-x64")]
    MacX64,
    #[serde(rename = "mac-x64dmg")]
    MacX64Dmg,
    #[serde(rename = "mac-arm64")]
    MacArm64,
    #[serde(rename = "mac-arm64dmg")]
    MacArm64Dmg,
}
#[derive(Debug, Clone, Default)]
pub struct Downloads {
    pub stable: IndexMap<String, HashMap<DownloadPlatform, DownloadInfo>>,
    pub unstable: IndexMap<String, HashMap<DownloadPlatform, DownloadInfo>>,
}

impl Downloads {
    pub fn get_versions(&self, unstable: bool) -> Vec<String> {
        if unstable {
            self.unstable.keys().cloned().collect()
        } else {
            self.stable.keys().cloned().collect()
        }
    }

    /// Newest stable version by semver, the API order and `latest` flag are unreliable.
    /// Falls back to the flagged, then the first entry if no version parses.
    pub fn get_latest_info(&self, platform: DownloadPlatform) -> Option<(String, DownloadInfo)> {
        let infos = || {
            self.stable
                .iter()
                .filter_map(|(version, platforms)| Some((version, platforms.get(&platform)?)))
        };
        infos()
            .filter_map(|(version, info)| {
                Some((semver::Version::parse(version).ok()?, version, info))
            })
            .max_by(|(a, ..), (b, ..)| a.cmp(b))
            .map(|(_, version, info)| (version, info))
            .or_else(|| infos().find(|(_, info)| info.latest.is_positive()))
            .or_else(|| infos().next())
            .map(|(version, info)| (version.clone(), info.clone()))
    }

    pub fn get_info(
        &self,
        unstable: bool,
        version: &String,
        platform: DownloadPlatform,
    ) -> Option<DownloadInfo> {
        let map = if unstable {
            &self.unstable
        } else {
            &self.stable
        };
        Some(map.get(version)?.get(&platform)?.clone())
    }
}

pub async fn load_versions() -> Result<Downloads, Box<dyn Error>> {
    let stable = get_downloads(STABLE_URL).await?;
    let unstable = get_downloads(UNSTABLE_URL).await?;

    log::info!(
        "fetched versions: {:?} stable, {:?} unstable",
        stable.len(),
        unstable.len()
    );
    Ok(Downloads { stable, unstable })
}

async fn get_downloads(
    url: &str,
) -> Result<IndexMap<String, HashMap<DownloadPlatform, DownloadInfo>>, Box<dyn Error>> {
    let resp = client()?.get(url).send().await?;
    let content = resp.text().await?;

    Ok(from_str(&content)?)
}

#[derive(PartialEq, Eq, Clone)]
pub struct FeedEntry {
    pub title: String,
    pub description: String,
    /// image urls in `description`
    pub images: Vec<String>,
    pub date: DateTime<Local>,
    pub link: String,
}

impl FeedEntry {
    fn from_rss(item: rss::Item) -> Option<FeedEntry> {
        let title = item.title?;
        let description = item
            .description
            .as_deref()
            .map(crate::vs::html::to_markdown)
            .unwrap_or_default();
        let images = crate::vs::html::image_urls(&description);
        let link = item.link?;
        let date = DateTime::parse_from_rfc2822(&item.pub_date?)
            .map(|dt| dt.with_timezone(&Local))
            .ok()?;

        Some(FeedEntry {
            title,
            description,
            images,
            date,
            link,
        })
    }
}

pub async fn load_news_feed() -> Result<Vec<FeedEntry>, Box<dyn Error>> {
    let resp = client()?.get(RSS_URL).send().await?;
    let bytes = resp.bytes().await?;

    let channel = Channel::read_from(&bytes[..])?;
    log::info!("got channel: {:?}", channel.title);

    Ok(channel
        .items
        .into_iter()
        .flat_map(FeedEntry::from_rss)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    type Versions = IndexMap<String, HashMap<DownloadPlatform, DownloadInfo>>;

    fn versions(entries: &[(&str, &str, i32)]) -> Result<Versions, json5::Error> {
        let json: Vec<String> = entries
            .iter()
            .map(|(version, platform, latest)| {
                format!(
                    r#""{version}": {{ "{platform}": {{ filename: "{version}", filesize: "1",
                        md5: "x", urls: {{ cdn: "c", local: "l" }}, latest: {latest} }} }}"#
                )
            })
            .collect();
        from_str(&format!("{{ {} }}", json.join(",")))
    }

    fn latest(stable: Versions) -> Option<String> {
        let downloads = Downloads {
            stable,
            ..Default::default()
        };
        downloads
            .get_latest_info(DownloadPlatform::Windows)
            .map(|(version, _)| version)
    }

    #[test]
    fn latest_is_highest_version_of_the_platform() -> Result<(), json5::Error> {
        let stable = versions(&[
            ("1.9.14", "windows", 1),
            ("1.10.0", "windows", 0),
            ("1.11.0", "linux", 0),
        ])?;
        assert_eq!(latest(stable).as_deref(), Some("1.10.0"));
        Ok(())
    }

    #[test]
    fn latest_falls_back_to_flag_without_semver() -> Result<(), json5::Error> {
        let stable = versions(&[("a", "windows", 0), ("b", "windows", 1)])?;
        assert_eq!(latest(stable).as_deref(), Some("b"));
        Ok(())
    }

    #[test]
    fn server_alias_is_linux_server() -> Result<(), json5::Error> {
        let stable = versions(&[("1.0.0", "server", 0)])?;
        assert!(stable["1.0.0"].contains_key(&DownloadPlatform::LinuxServer));
        Ok(())
    }
}
