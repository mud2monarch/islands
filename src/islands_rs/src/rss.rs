use anyhow::Result;
use rss::{ChannelBuilder, Enclosure, ItemBuilder};
use rusqlite::Connection;

use crate::types::{EpisodeForRss, Podcast, generate_episode_object_key};

pub fn build_feed(conn: &Connection, podcast: &Podcast) -> Result<()> {
    let podcast_uid = &podcast.uid;
    let mut stmt = conn.prepare(
        "
        SELECT
            episode_uid,
            podcast_uid,
            title,
            description,
            pub_date,
            mp3_bytes_len
        FROM episodes
        WHERE status = 'uploaded' and podcast_uid = ?1
        ",
    )?;
    let episodes: Vec<EpisodeForRss> = stmt
        .query_map([podcast_uid], |row| {
            let episode_uid: String = row.get("episode_uid")?;
            let r2_key = generate_episode_object_key(podcast_uid, &episode_uid);

            let bytes_len: Option<i64> = row.get("mp3_bytes_len")?;
            let title: String = row.get("title")?;
            let description: String = row.get("description")?;
            let pub_date: String = row.get("pub_date")?;

            Ok(EpisodeForRss {
                r2_key,
                bytes_len,
                title,
                description,
                pub_date,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // stoppd here 12/13
    Ok(())
}
