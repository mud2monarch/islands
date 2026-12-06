use chrono::{DateTime, Local};

pub struct Episode {
    pub audio_url: String,
    pub pub_date: DateTime<Local>,
    // The RSS <item.guid> if it exists. If not, the blake3_hash({pub_date}{rich_title})
    // File locations use {podcast_uid}/{episode_uid}
    pub uid: String,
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

impl std::fmt::Display for EpisodeStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            Self::Parsed => String::from("Parsed"),
            Self::Downloaded => String::from("Downloaded"),
            Self::Processed => String::from("Processed"),
            Self::Uploaded => String::from("Uploaded"),
            Self::Published => String::from("Published"),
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
