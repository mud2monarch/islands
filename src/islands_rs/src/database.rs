use std::collections::HashSet;

use log::warn;
use rusqlite::Connection;

use crate::{
    PRINTER,
    types::{EpisodeForProcessing, EpisodeStatus, generate_episode_object_key},
};

const DB_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS episodes (
    episode_uid TEXT PRIMARY KEY,
    podcast_uid TEXT NOT NULL,
    status TEXT NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    -- As RFC 2822
    pub_date TEXT NOT NULL,
    -- As RFC 3339
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    -- As RFC 3339
    last_modified_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    mp3_bytes_len INTEGER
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
pub fn create_episode(
    conn: &Connection,
    episode: &EpisodeForProcessing,
) -> Result<(), anyhow::Error> {
    let pub_date = PRINTER.zoned_datetime_to_string(&episode.pub_date)?;
    conn.execute(
        "INSERT INTO episodes (
            episode_uid,
            podcast_uid,
            status,
            title,
            description,
            pub_date,
            created_at,
            last_modified_at,
            mp3_bytes_len
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')), (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')), NULL)
        ON CONFLICT(episode_uid) DO NOTHING",
        [
            &episode.episode_uid,
            &episode.podcast.uid,
            &episode.episode_status.to_string(),
            &episode.rich_title,
            &episode.description,
            &pub_date,
        ],
    )?;

    Ok(())
}

pub fn update_episode_status(
    conn: &Connection,
    status: &EpisodeStatus,
    episode_uid: &str,
) -> Result<(), rusqlite::Error> {
    if status == &EpisodeStatus::Uploaded {
        warn!(
            "You're using update_episode_status to set an episode as 'uploaded'. Use mark_episode_uploaded and add bytes length as well."
        )
    }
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

// We need a special function to set the status to uploaded because doing so requires the num of mp3 bytes to be set
pub fn mark_episode_uploaded(
    conn: &Connection,
    bytes_len: &u64,
    episode_uid: &str,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "UPDATE episodes
            SET mp3_bytes_len = (?1), status = 'uploaded', last_modified_at = (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
        WHERE episode_uid = (?2)
        ",
        [&bytes_len.to_string(), episode_uid],
    )?;
    Ok(())
}

pub fn get_all_completed_episodes(conn: &Connection) -> Result<HashSet<String>, rusqlite::Error> {
    let mut episodes = HashSet::new();
    let mut stmt = conn.prepare(
        "
        SELECT
            podcast_uid,
            episode_uid
        FROM episodes
        WHERE status in ('uploaded', 'deleted')
        ",
    )?;
    let rows = stmt
        .query_map([], |row| {
            let podcast_uid: String = row.get("podcast_uid")?;
            let episode_uid: String = row.get("episode_uid")?;
            Ok((podcast_uid, episode_uid))
        })?
        .collect::<Result<Vec<_>, rusqlite::Error>>()?;

    for episode in rows {
        let key = generate_episode_object_key(&episode.0, &episode.1);
        if !episodes.insert(key.clone()) {
            warn!("attempted to insert {key} but it was already present.");
        };
    }

    Ok(episodes)
}

// Functions for podcast_uids
pub fn get_podcast_uid_map(conn: &Connection) -> Result<Vec<(String, String)>, rusqlite::Error> {
    let mut stmt = conn.prepare("SELECT podcast_uid, title from podcast_uids")?;
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, rusqlite::Error>>()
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
        "INSERT INTO podcast_uids (podcast_uid, title)
        VALUES (?1, ?2)
        ON CONFLICT(podcast_uid) DO UPDATE SET title = excluded.title;
        ",
        [uid, title],
    )?;
    Ok(())
}
