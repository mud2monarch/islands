use anyhow::Result;
use jiff::ZonedDateTime;
use rss::Channel;
use rusqlite::Connection;

use crate::{config::PodcastConfig, database};

pub struct EpisodeForProcessing {
    pub audio_url: String,
    pub pub_date: ZonedDateTime,
    // The blake3_hash(item.guid) if it exists. If not, the blake3_hash({pub_date}{rich_title})
    // File locations are keyed on {podcast_uid}/{episode_uid}
    pub episode_uid: String,
    pub rich_title: String,
    pub description: String,
    pub podcast: Podcast,
    pub episode_status: EpisodeStatus,
}

#[derive(PartialEq, Eq)]
pub enum EpisodeStatus {
    Parsed,
    Downloaded,
    // I.e., processed via llm and also cut with ffmpeg
    // Right now this is a big step because we don't write the llm results to disk
    Processed,
    Uploaded,
}

#[derive(Debug)]
pub struct EpisodeForRss {
    pub episode_uid: String,
    pub r2_key: String,
    pub bytes_len: Option<i64>,
    pub title: String,
    pub description: String,
    pub pub_date: String,
}

pub fn generate_episode_object_key(podcast_uid: &str, episode_uid: &str) -> String {
    format!("{podcast_uid}/{episode_uid}.mp3")
}

impl std::fmt::Display for EpisodeStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            Self::Parsed => String::from("parsed"),
            Self::Downloaded => String::from("downloaded"),
            Self::Processed => String::from("processed"),
            Self::Uploaded => String::from("uploaded"),
        };

        f.write_str(&label)
    }
}

#[derive(Clone, Eq, PartialEq, Hash)]
pub struct Podcast {
    pub title: String,
    pub description: String,
    pub link: String,
    pub last_build_date: Option<ZonedDateTime>,
    pub image_url: Option<String>,
    pub rss_url: String,
    // This is blake3_hash(lower(rss_url))
    pub uid: String,
}

impl Podcast {
    pub fn from_channel(
        channel: &Channel,
        config: &PodcastConfig,
        conn: &Connection,
    ) -> Result<Self> {
        let title = channel.title.to_string();
        let last_build_date = if let Some(last_build_date_string) = channel.last_build_date() {
            Some(jiff::fmt::rfc2822::parse(last_build_date_string)?)
        } else {
            None
        };

        let image_url = if let Some(image) = channel.image() {
            Some(image.url.clone())
        } else {
            None
        };
        let podcast_unique_id =
            blake3::hash(config.rss_url.to_ascii_lowercase().as_bytes()).to_string();

        database::create_podcast_uid(&conn, &podcast_unique_id, &title)?;

        let podcast = Podcast {
            title,
            description: channel.description().to_string(),
            link: channel.link().to_string(),
            last_build_date,
            image_url,
            rss_url: config.rss_url.clone(),
            uid: podcast_unique_id,
        };

        Ok(podcast)
    }
}
