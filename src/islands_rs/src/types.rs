use chrono::{DateTime, Local};

pub struct Episode {
    pub audio_url: String,
    pub pub_date: DateTime<Local>,
    // The RSS <item.guid> if it exists. If not, the blake3_hash({pub_date}{rich_title})
    // File locations use {podcast_uid}/{episode_uid}
    pub episode_uid: String,
    pub rich_title: String,
    pub description: String,
    pub podcast: Podcast,
    pub episode_status: EpisodeStatus,
}

pub enum EpisodeStatus {
    Parsed,
    Downloaded,
    // I.e., processed via llm and also cut with ffmpeg
    // Right now this is a big step because we don't write the llm results to disk
    Processed,
    Uploaded,
    Published,
}

pub fn episode_object_key(podcast_uid: &str, episode_uid: &str) -> String {
    format!("output/{podcast_uid}/{episode_uid}.mp3")
}

impl std::fmt::Display for EpisodeStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            Self::Parsed => String::from("parsed"),
            Self::Downloaded => String::from("downloaded"),
            Self::Processed => String::from("processed"),
            Self::Uploaded => String::from("uploaded"),
            Self::Published => String::from("published"),
        };

        f.write_str(&label)
    }
}

#[derive(Clone)]
pub struct Podcast {
    pub title: String,
    pub description: String,
    pub link: String,
    pub last_build_date: Option<DateTime<Local>>,
    pub image_url: Option<String>,
    pub rss_url: String,
    // This is blake3_hash(lower(rss_url))
    pub uid: String,
}
