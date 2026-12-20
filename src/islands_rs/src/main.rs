mod config;
mod database;
mod processing;
mod rss;
mod types;
use crate::config::get_episodes_from_toml;
use crate::database::{
    get_all_uploaded_episodes, get_podcast_title_from_uid, get_podcast_uid_map, init_db,
    mark_episode_uploaded, update_episode_status,
};
use crate::processing::{get_content_chunks, get_ffmpeg_command_from_chunks};
use crate::rss::build_rss_feed;
use crate::types::{EpisodeForProcessing, EpisodeStatus, generate_episode_object_key};
use anyhow::Error;
use aws_sdk_s3 as s3;
use aws_sdk_s3::primitives::ByteStream;
use jiff::fmt::rfc2822::DateTimePrinter;
use log::{debug, error, info, warn};
use reqwest::Client;
use rusqlite::Connection;
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::{env, fs};

pub(crate) const PRINTER: DateTimePrinter = DateTimePrinter::new();
pub(crate) const SYSTEM_TZ: &str = "America/New_York";
const CLEANUP_LOCAL: bool = true;
const PODCAST_TOMLS_DIR: &str = "tomls/";
const LOCAL_INPUT_DIR: &str = "input/";
const LOCAL_OUTPUT_DIR: &str = "output/";

#[tokio::main]
async fn main() -> Result<(), Error> {
    env_logger::init();
    dotenvy::dotenv().ok();

    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(15 * 60))
        .build()?;
    let conn = Connection::open("islands_rs.db")?;

    init_db(&conn)?;
    let uploaded_episode_keys = get_all_uploaded_episodes(&conn)?;

    let r2_bucket_name = env::var("BUCKET_NAME").expect("R2 bucket name not set in .env");
    let r2_bucket_url = env::var("BUCKET_ENDPOINT_URL").expect("R2 bucket url not set in .env");
    let r2_access_key_id =
        env::var("ACCESS_KEY_ID").expect("Cloudflare Access Key ID not set in .env");
    let r2_secret_access_key =
        env::var("SECRET_ACCESS_KEY").expect("Cloudflare secret access key not set in .env");
    let r2_config = aws_config::from_env()
        .endpoint_url(r2_bucket_url)
        .credentials_provider(aws_sdk_s3::config::Credentials::new(
            r2_access_key_id,
            r2_secret_access_key,
            None,
            None,
            "R2",
        ))
        .region("auto")
        .load()
        .await;
    let r2_client = s3::Client::new(&r2_config);

    // Get all podcast TOMLs and parse them
    let mut tomls = Vec::new();
    for entry in std::fs::read_dir(PODCAST_TOMLS_DIR)? {
        let entry = entry?;
        let path = entry.path();

        if !entry.file_type()?.is_file() || !path.extension().is_some_and(|ext| ext == "toml") {
            continue;
        }

        tomls.push(path);
    }

    let mut episodes: Vec<EpisodeForProcessing> = Vec::new();
    for path in tomls {
        let episodes_to_process = get_episodes_from_toml(&path, &client, &conn).await?;
        episodes.extend(episodes_to_process);
    }
    // Filter out already-uploaded episodes from episodes to be processed.
    episodes.retain(|episode| {
        let key = generate_episode_object_key(&episode.podcast.uid, &episode.episode_uid);
        !uploaded_episode_keys.contains(&key)
    });

    // This doesn't seem like the most elegant way to collect podcasts but :shrug: for now.
    // TODO: This maybe doesn't work? My thinking is it only collects (and then writes) RSS feeds that have changed. Which.. might be okay?
    let mut podcasts = HashSet::new();
    for item in &mut episodes {
        info!("Processing episode {}", item.rich_title);
        if podcasts.insert(item.podcast.clone()) {
            info!("Added new podcast: {}", item.podcast.title);
        };

        let filename = format!("{}.mp3", &item.episode_uid);
        // Download audio to input/{item.podcast.unique_id}/{item.unique_id}.mp3
        let input_dir = Path::new(LOCAL_INPUT_DIR).join(&item.podcast.uid);
        fs::create_dir_all(&input_dir)?;
        let input_filepath = input_dir.join(&filename);

        let mut response = client
            .get(&item.audio_url)
            .send()
            .await?
            .error_for_status()?;
        let mut file = fs::File::create(&input_filepath)?;

        while let Some(chunk) = response.chunk().await? {
            file.write_all(&chunk)?;
        }

        update_episode_status(&conn, &EpisodeStatus::Downloaded, &item.episode_uid)?;
        item.episode_status = EpisodeStatus::Downloaded;

        // Call LLM on audio with no overrides
        let islands =
            match get_content_chunks(&client, &input_filepath, None, None, None, None).await {
                Ok(islands) => islands,
                Err(e) => {
                    warn!("Failed to process {} via Openrouter.", item.rich_title);
                    error!("got error {}", e);
                    continue;
                }
            };
        // Write processed episode to disk
        let output_dir = Path::new(LOCAL_OUTPUT_DIR).join(&item.podcast.uid);
        let output_filepath = output_dir.join(&filename);
        let status = get_ffmpeg_command_from_chunks(
            &input_filepath,
            &islands.content_chunks,
            &output_dir,
            &output_filepath,
        )?
        .status()?;

        if !status.success() {
            warn!(
                "FFMPEG exited with {status} for {} in podcast {}.",
                item.rich_title, item.podcast.title
            );
            continue;
        } else {
            update_episode_status(&conn, &EpisodeStatus::Processed, &item.episode_uid)?;
            item.episode_status = EpisodeStatus::Processed;

            info!("Successfully processed podcast {}", item.rich_title);
            debug!("Saved podcast to {}", &output_filepath.display());
        }

        let mp3_bytes_len = std::fs::metadata(&output_filepath)?.len();

        // Upload new podcast to R2
        let body = ByteStream::from_path(&output_filepath).await?;
        // Use this key generator whenever uploading to r2 or downloading from r2
        let object_key = generate_episode_object_key(&item.podcast.uid, &item.episode_uid);

        r2_client
            .put_object()
            .bucket(&r2_bucket_name)
            .key(&object_key)
            .body(body)
            .send()
            .await?;

        mark_episode_uploaded(&conn, &mp3_bytes_len, &item.episode_uid)?;
        item.episode_status = EpisodeStatus::Uploaded;

        if CLEANUP_LOCAL {
            fs::remove_file(&input_filepath)?;
            fs::remove_file(&output_filepath)?;
        }

        info!(
            "Successfully saved podcast {} to R2 at {}",
            item.rich_title, object_key,
        );
    }

    for podcast in podcasts {
        let channel = build_rss_feed(&conn, &podcast)?;
        let mut xml = Vec::new();
        channel.pretty_write_to(&mut xml, b' ', 2)?;

        let raw_title = get_podcast_title_from_uid(&conn, &podcast.uid)?;
        let slug = raw_title
            .split_whitespace()
            .take(5)
            .map(|word| {
                word.chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .collect::<String>()
            })
            .collect::<String>();
        let filename = format!("{slug}-{}.xml", &podcast.uid[0..8]);

        r2_client
            .put_object()
            .bucket(&r2_bucket_name)
            .key(&filename)
            .body(ByteStream::from(xml))
            .send()
            .await?;

        info!("Wrote RSS feed to R2 at {filename}");
    }

    // write podcast map
    let podcast_uids = get_podcast_uid_map(&conn)?;
    let podcast_uid_map = podcast_uids
        .into_iter()
        .map(|pair| format!("{} = {} \n", pair.0, pair.1))
        .collect::<String>();
    r2_client
        .put_object()
        .bucket(&r2_bucket_name)
        .key("podcast_uid_map.txt")
        .body(ByteStream::from(podcast_uid_map.into_bytes()))
        .send()
        .await?;

    Ok(())
}
