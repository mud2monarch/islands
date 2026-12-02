use chrono::{DateTime, Local};

pub struct EpisodeToProcess {
    pub audio_url: String,
    pub pub_date: DateTime<Local>,
    pub rich_title: String,
    pub podcast: Podcast,
    // This should be {date}{title}, lowercase, with all special characters and whitespace removed
    // While weak, this is treated as unique and used as a key for filesystems
    // Importantly, you should be able to derive the location of the
    //  1) audio file
    //  2) new audio file
    // based on a combination of the podcast.unique_id and self.unique_id
    pub unique_id: String,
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

impl EpisodeStatus {
    pub fn to_string(&self) -> String {
        match &self {
            Self::Parsed => String::from("Parsed"),
            Self::Downloaded => String::from("Downloaded"),
            Self::Processed => String::from("Processed"),
            Self::Uploaded => String::from("Uploaded"),
            Self::Published => String::from("Published"),
        }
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
    // This should be the rss url, lowercase, with all special characters and whitespace removed
    // While weak, this is treated as unique and used as a key for filesystems
    pub unique_id: String,
}
