use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{config::PodcastConfig, database::create_podcast_uid};
use anyhow::{Context, Result, bail};
use aws_sdk_s3::primitives::ByteStream;
use jiff::ZonedDateTime;
use log::{error, info};
use rss::{Channel, Image};

pub struct App {
    pub settings: IslandsSettings,
    pub conn: rusqlite::Connection,
    pub http_client: reqwest::Client,
    pub r2_client: aws_sdk_s3::Client,
}

pub enum RunMode {
    Normal,
    Dry,
    Adhoc(PathBuf),
}

pub struct IslandsSettings {
    pub cleanup_local: bool,
    pub cleanup_object_storage: bool,
    pub write_all_rss: bool,
    pub reprocess_images: bool,
    pub r2_bucket_name: String,
    pub public_bucket_root: String,
    pub tomls_dir: String,
    pub input_dir: String,
    pub output_dir: String,
    pub model_override: Option<String>,
    pub effort_override: Option<String>,
    pub path_to_prompt_override: Option<String>,
    pub system_tz: String,
    pub run_mode: RunMode,
}

pub struct EpisodeForProcessing {
    pub audio_url: String,
    pub pub_date: ZonedDateTime,
    // The blake3_hash(item.guid) if it exists. If not, the blake3_hash({pub_date}{rich_title})
    // File locations are keyed on {podcast_uid}/{episode_uid}
    pub episode_uid: String,
    pub rich_title: String,
    pub description: String,
    pub podcast: Podcast,
    pub episode_status: EpisodeStatus,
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
    pub r2_retain: usize,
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
            match islands_app.settings.run_mode {
                RunMode::Dry => Some(image.clone()),
                _ => match reprocess_image(islands_app, image.clone(), &podcast_unique_id).await {
                    Ok(image) => Some(image),
                    Err(e) => {
                        error!("Failed to reprocess image with error: {:#}", e);
                        Some(image.clone())
                    }
                },
            }
        } else {
            None
        };

        match islands_app.settings.run_mode {
            RunMode::Dry => {}
            _ => create_podcast_uid(&islands_app.conn, &podcast_unique_id, &title)?,
        }

        let podcast = Podcast {
            title,
            description: channel.description().to_string(),
            link: channel.link().to_string(),
            last_build_date,
            image,
            rss_url: config.rss_url.clone(),
            uid: podcast_unique_id,
            r2_retain: config.r2_retain,
        };

        Ok(podcast)
    }
}

/// Function to download the podcast image, add a red border, upload to R2
/// and use that image for the modified podcast instead.
async fn reprocess_image(islands_app: &App, image: Image, podcast_uid: &String) -> Result<Image> {
    info!("Processing image for {podcast_uid}.");
    let r2_bucket_name =
        env::var("BUCKET_NAME").expect("Object storage bucket name not set in .env");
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
    info!("uploaded image to {new_image_url}.");

    Ok(Image {
        url: new_image_url,
        title: image.title,
        link: image.link,
        width: image.width,
        height: image.height,
        description: image.description,
    })
}

#[derive(PartialEq, Eq)]
pub enum EpisodeStatus {
    Parsed,
    Downloaded,
    // I.e., processed via llm and also cut with ffmpeg
    // Right now this is a big step because we don't write the llm results to disk
    Processed,
    Uploaded,
    Deleted,
}

#[derive(Debug)]
pub struct EpisodeForRss {
    pub episode_uid: String,
    pub r2_key: String,
    pub bytes_len: Option<i64>,
    pub title: String,
    pub description: String,
    pub pub_date: String,
}

pub fn generate_episode_object_key(podcast_uid: &str, episode_uid: &str) -> String {
    format!("{podcast_uid}/{episode_uid}.mp3")
}

impl std::fmt::Display for EpisodeStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            Self::Parsed => String::from("parsed"),
            Self::Downloaded => String::from("downloaded"),
            Self::Processed => String::from("processed"),
            Self::Uploaded => String::from("uploaded"),
            Self::Deleted => String::from("deleted"),
        };

        f.write_str(&label)
    }
}
