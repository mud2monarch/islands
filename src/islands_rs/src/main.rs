mod config;
mod database;
mod llm;
mod types;
use crate::config::get_episodes_from_toml;
use crate::llm::{get_content_chunks, get_ffmpeg_command_from_chunks};
use crate::types::{Episode, EpisodeStatus};
use anyhow::Error;
use log::{info, warn};
use reqwest::Client;
use rusqlite::Connection;
use std::fs;
use std::io::Write;
use std::path::Path;

const PODCAST_TOMLS_DIR: &str = "tomls/";

#[tokio::main]
async fn main() -> Result<(), Error> {
    let test_conn = Connection::open_in_memory()?;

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

    let mut podcasts: Vec<Episode> = Vec::new();
    for path in tomls {
        let episodes_to_process: Vec<Episode> =
            get_episodes_from_toml(&path, &client, &test_conn).await?;

        podcasts.extend(episodes_to_process);
    }

    for item in &mut podcasts {
        info!("Processing podcast {}", item.rich_title);
        let filename = format!("{}.mp3", &item.uid);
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

        item.episode_status = EpisodeStatus::Downloaded;
        let _ = database::update_episode_status(&test_conn, &item.uid, &item.episode_status)?;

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
        } else {
            item.episode_status = EpisodeStatus::Processed;
            let _ = database::update_episode_status(&test_conn, &item.uid, &item.episode_status)?;

            info!("Successfully processed podcast {}", item.rich_title);
        }
    }
    Ok(())
}
