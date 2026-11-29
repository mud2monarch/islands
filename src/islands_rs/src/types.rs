use chrono::{DateTime, Local};

pub struct PodcastToProcess {
    audio_url: String,
    pub_date: DateTime<Local>,
    rich_title: String,
    // This should be {date}{title} with all whitespace removed
    // This is treated as unique and used as a key for filesystems
    unique_id: String,
}
