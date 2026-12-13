use std::collections::HashMap;

use chrono::Local;
use rusqlite::Connection;

use crate::types::{Episode, EpisodeStatus};

// All strings should be lowercase
// Can I enforce this invariant in sqlite?
const DB_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS episodes (
    episode_uid TEXT PRIMARY KEY,
    podcast_uid TEXT NOT NULL,
    status TEXT NOT NULL,
    title TEXT,
    description TEXT,
    pub_date TEXT,
    -- As RFC 3339
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    -- As RFC 3339
    last_modified_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE TABLE IF NOT EXISTS podcast_uids (
    podcast_uid TEXT PRIMARY KEY,
    title TEXT NOT NULL
);";

pub fn init_db(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(DB_SCHEMA)?;
    Ok(())
}

// Functions for episodes
pub fn create_episode(conn: &Connection, episode: &Episode) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT INTO episodes (
            episode_uid,
            podcast_uid,
            status,
            title,
            description,
            pub_date,
            created_at,
            last_modified_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6,(strftime('%Y-%m-%dT%H:%M:%SZ', 'now')), (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
        [
            &episode.episode_uid,
            &episode.podcast.uid,
            &episode.episode_status.to_string(),
            &episode.rich_title,
            &episode.description,
            &episode.pub_date.to_rfc3339(),
        ],
    )?;

    Ok(())
}

pub fn update_episode_status(
    conn: &Connection,
    episode_uid: &str,
    status: &EpisodeStatus,
) -> Result<(), rusqlite::Error> {
    let status: String = status.to_string();
    conn.execute(
        "UPDATE episodes
        SET status = (?1), last_modified_at = (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
        WHERE episode_uid = (?2)
        ",
        [&status, episode_uid],
    )?;

    Ok(())
}

// Functions for podcast_uids
pub fn get_podcast_uid_map(conn: &Connection) -> Result<HashMap<String, String>, rusqlite::Error> {
    let mut stmt = conn.prepare("SELECT podcast_uid, title from podcast_uids")?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

pub fn get_podcast_title_from_uid(conn: &Connection, uid: &str) -> Result<String, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "
        select title
        from podcast_uids
        where podcast_uid = (?1)
    ",
    )?;
    stmt.query_one([uid], |row| row.get(0))
}

pub fn create_podcast_uid(
    conn: &Connection,
    uid: &str,
    title: &str,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT INTO podcast_uids (podcast_uid, title) VALUES (?1, ?2)",
        [uid, title],
    )?;
    Ok(())
}
