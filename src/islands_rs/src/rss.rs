use crate::{
    PRINTER,
    config::PodcastConfig,
    database,
    types::{App, Podcast},
};
use anyhow::{Context, Result, bail};
use aws_sdk_s3::primitives::ByteStream;
use jiff::ZonedDateTime;
use rss::{Channel, ChannelBuilder, Enclosure, Image, Item, ItemBuilder};
use std::{env, path::Path, process::Command};

use crate::types::{EpisodeForRss, generate_episode_object_key};

pub fn build_rss_feed(islands_app: &App, podcast: &Podcast) -> Result<Channel> {
    let podcast_uid = &podcast.uid;
    let mut stmt = islands_app.conn.prepare(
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
                episode_uid,
                r2_key,
                bytes_len,
                title,
                description,
                pub_date,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let items = episodes
        .into_iter()
        .map(|episode| {
            let r2_bucket_url =
                env::var("BUCKET_ENDPOINT_URL").expect("R2 bucket url not set in .env");
            let url = format!("{r2_bucket_url}/{}", episode.r2_key);
            let length = if let Some(bytes_len) = episode.bytes_len {
                bytes_len.to_string()
            } else {
                "0".to_string()
            };

            let episode_guid = rss::Guid {
                value: episode.episode_uid,
                permalink: false,
            };
            let enclosure = Enclosure {
                url,
                length,
                mime_type: "audio/mpeg".to_string(),
            };

            ItemBuilder::default()
                .title(episode.title)
                .description(episode.description)
                .pub_date(episode.pub_date)
                .enclosure(enclosure)
                .guid(episode_guid)
                .build()
        })
        .collect::<Vec<Item>>();

    let current_date = PRINTER
        .zoned_datetime_to_string(&ZonedDateTime::now().in_tz(&islands_app.settings.system_tz)?)?;
    let channel = ChannelBuilder::default()
        .title(&podcast.title)
        .image(podcast.image.clone())
        .description(&podcast.description)
        .link(&podcast.link)
        .items(items)
        .last_build_date(current_date.clone())
        .pub_date(current_date)
        .build();

    Ok(channel)
}
