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
    Llmed,
    Ffmpeged,
    Uploaded,
    Published,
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
