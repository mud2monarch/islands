mod config;
mod database;
mod processing;
mod rss;
mod types;
use crate::config::get_episodes_from_toml;
use crate::database::{init_db, mark_episode_uploaded, update_episode_status};
use crate::processing::{get_content_chunks, get_ffmpeg_command_from_chunks};
use crate::types::{EpisodeForProcessing, EpisodeStatus, generate_episode_object_key};
use anyhow::{Context, Error};
use aws_sdk_s3 as s3;
use aws_sdk_s3::primitives::ByteStream;
use log::{debug, info, warn};
use reqwest::Client;
use rusqlite::Connection;
use std::io::Write;
use std::path::Path;
use std::{env, fs};

const PODCAST_TOMLS_DIR: &str = "tomls/";

#[tokio::main]
async fn main() -> Result<(), Error> {
    dotenvy::dotenv().ok();
    let test_conn = Connection::open("islands_rs.db")?;
    init_db(&test_conn)?;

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

    env_logger::init();
    let client = Client::new();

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
        let episodes_to_process: Vec<EpisodeForProcessing> =
            get_episodes_from_toml(&path, &client, &test_conn).await?;

        episodes.extend(episodes_to_process);
    }

    for item in &mut episodes {
        info!("Processing episode {}", item.rich_title);
        let filename = format!("{}.mp3", &item.episode_uid);
        // Download audio to input/{item.podcast.unique_id}/{item.unique_id}.mp3
        let input_dir = Path::new("input/").join(&item.podcast.uid);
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

        update_episode_status(&test_conn, &EpisodeStatus::Downloaded, &item.episode_uid)?;
        item.episode_status = EpisodeStatus::Downloaded;

        // Call LLM on audio with no overrides
        let islands = get_content_chunks(&client, &input_filepath, None, None, None, None).await?;

        // Write new podcast to disk
        let output_dir = Path::new("output/").join(&item.podcast.uid);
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
            update_episode_status(&test_conn, &EpisodeStatus::Processed, &item.episode_uid)?;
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

        mark_episode_uploaded(&test_conn, &mp3_bytes_len, &item.episode_uid)?;
        item.episode_status = EpisodeStatus::Uploaded;

        info!(
            "Successfully saved podcast {} to R2 at {}",
            item.rich_title, object_key,
        );
    }

    // Parse RSS
    Ok(())
}
