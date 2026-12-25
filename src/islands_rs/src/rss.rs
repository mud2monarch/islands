use crate::{PRINTER, config::PodcastConfig, database, types::App};
use anyhow::{Context, Result, bail};
use aws_sdk_s3::primitives::ByteStream;
use jiff::ZonedDateTime;
use log::error;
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

#[derive(Clone)]
pub struct Podcast {
    pub title: String,
    pub description: String,
    pub link: String,
    pub last_build_date: Option<ZonedDateTime>,
    pub image: Option<Image>,
    pub rss_url: String,
    // This is blake3_hash(lower(rss_url))
    pub uid: String,
}

impl Podcast {
    pub async fn from_channel(
        islands_app: &App,
        channel: &Channel,
        config: &PodcastConfig,
    ) -> Result<Self> {
        let title = channel.title.to_string();
        let last_build_date = if let Some(last_build_date_string) = channel.last_build_date() {
            Some(jiff::fmt::rfc2822::parse(last_build_date_string)?)
        } else {
            None
        };

        let podcast_unique_id =
            blake3::hash(config.rss_url.to_ascii_lowercase().as_bytes()).to_string();

        // Here we want to modify the Image and re-save it
        let image = if let Some(image) = channel.image() {
            match reprocess_image(islands_app, image.clone(), &podcast_unique_id).await {
                Ok(image) => Some(image),
                Err(e) => {
                    error!("Failed to reprocess image with error: {:#}", e);
                    Some(image.clone())
                }
            }
        } else {
            None
        };

        database::create_podcast_uid(&islands_app.conn, &podcast_unique_id, &title)?;

        let podcast = Podcast {
            title,
            description: channel.description().to_string(),
            link: channel.link().to_string(),
            last_build_date,
            image,
            rss_url: config.rss_url.clone(),
            uid: podcast_unique_id,
        };

        Ok(podcast)
    }
}

/// Function to download the podcast image, add a red border, upload to R2
/// and use that image for the modified podcast instead.
async fn reprocess_image(islands_app: &App, image: Image, podcast_uid: &String) -> Result<Image> {
    let r2_bucket_name = env::var("BUCKET_NAME").expect("R2 bucket name not set in .env");
    let r2_key = format!("{}/image.png", podcast_uid);
    // This is known/derivable already.
    let new_image_url = format!("{}/{r2_key}", islands_app.settings.public_bucket_root);

    let image_exists = if islands_app.settings.reprocess_images {
        false
    } else {
        islands_app
            .r2_client
            .head_object()
            .bucket(&r2_bucket_name)
            .key(&r2_key)
            .send()
            .await
            .is_ok()
    };
    if image_exists {
        return Ok(Image {
            url: new_image_url,
            title: image.title,
            link: image.link,
            width: image.width,
            height: image.height,
            description: image.description,
        });
    }

    // start download
    let bytes = islands_app
        .http_client
        .get(&image.url)
        .send()
        .await
        .context("Couldn't send request for podcast image")?
        .error_for_status()
        .context("Received error while requesting podcast image")?
        .bytes()
        .await
        .context("Failed to get bytes for podcast image")?;

    let input_image_path = Path::new(&islands_app.settings.input_dir).join("podcast_image.png");
    std::fs::create_dir_all(&islands_app.settings.input_dir)?;
    std::fs::write(&input_image_path, &bytes)?;

    let output_image_path = Path::new(&islands_app.settings.output_dir).join("podcast_image.png");
    std::fs::create_dir_all(&islands_app.settings.output_dir)?;

    let mut command = Command::new("ffmpeg");
    command
        .arg("-i")
        .arg(&input_image_path)
        .args([
            "-vf",
            "drawbox=x=0:y=0:w=iw:h=ih:color=red:t=iw/25",
            "-frames:v",
            "1",
            "-y",
            "-update",
            "1",
        ])
        .arg(&output_image_path);

    let status = command
        .status()
        .context("Running ffmpeg to reprocess podcast image.")?;
    if !status.success() {
        bail!("FFMPEG failed to reprocess podcast image: {status}.")
    };

    let bytes = ByteStream::from_path(&output_image_path).await?;
    islands_app
        .r2_client
        .put_object()
        .bucket(&r2_bucket_name)
        .key(&r2_key)
        .body(bytes)
        .content_type("image/png")
        .send()
        .await?;

    if islands_app.settings.cleanup_local {
        std::fs::remove_file(input_image_path)?;
        std::fs::remove_file(output_image_path)?;
    }

    Ok(Image {
        url: new_image_url,
        title: image.title,
        link: image.link,
        width: image.width,
        height: image.height,
        description: image.description,
    })
}
