const DB_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS episodes (
    podcast_uid TEXT NOT NULL,
    episode_uid TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    pub_date TEXT NOT NULL DEFAULT '',
    output_bucket_key TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_modified_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);";
