use jiff::ZonedDateTime;

use crate::rss::Podcast;

pub struct App {
    pub settings: IslandsSettings,
    pub conn: rusqlite::Connection,
    pub http_client: reqwest::Client,
    pub r2_client: aws_sdk_s3::Client,
}

pub struct IslandsSettings {
    pub cleanup_local: bool,
    pub write_all_rss: bool,
    pub r2_bucket_name: String,
    pub public_bucket_url: String,
}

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
