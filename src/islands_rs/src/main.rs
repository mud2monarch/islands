mod config;
mod database;
mod llm;
mod types;
use crate::config::get_podcasts_from_toml;
use crate::llm::{get_content_chunks, get_ffmpeg_command_from_chunks};
use crate::types::{EpisodeStatus, EpisodeToProcess};
use anyhow::Error;
use log::{info, warn};
use reqwest::Client;
use std::fs;
use std::io::Write;
use std::path::Path;

const PODCAST_TOMLS_DIR: &str = "src/tomls/";

#[tokio::main]
async fn main() -> Result<(), Error> {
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

    let mut podcasts: Vec<EpisodeToProcess> = Vec::new();
    for path in tomls {
        let episodes_to_process: Vec<EpisodeToProcess> =
            get_podcasts_from_toml(&path, &client).await?;

        podcasts.extend(episodes_to_process);
    }

    for item in &mut podcasts {
        info!("Processing podcast {}", item.rich_title);
        let filename = format!("{}.mp3", &item.unique_id);
        // Download audio to input/{item.podcast.unique_id}/{item.unique_id}.mp3
        let input_dir = Path::new("input/").join(&item.podcast.unique_id);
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

        // Call LLM on audio with no overrides
        let islands = get_content_chunks(&client, &input_filepath, None, None, None, None).await?;

        // Write new podcast to disk
        let output_dir = Path::new("output/").join(&item.podcast.unique_id);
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
                item.unique_id, item.podcast.unique_id
            );
        } else {
            item.episode_status = EpisodeStatus::Processed;
            info!("Successfully processed podcast {}", item.rich_title);
        }
    }
    Ok(())
}
