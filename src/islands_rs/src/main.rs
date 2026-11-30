mod config;
mod llm;
mod types;
use crate::config::{
    Filter, FilterContains, FilterField, FilterMode, FilterRule, PodcastConfig,
    get_podcasts_from_toml,
};
use crate::llm::{ContentChunk, get_content_chunks, get_ffmpeg_command_from_chunks};
use crate::types::PodcastToProcess;
use anyhow::{Context, Error};
use llm::SetOfContentChunks;
use log::{info, warn};
use reqwest::Client;
use rss::{Channel, Item};
use serde::Deserialize;
use std::fs;
use std::io::{BufReader, Write};
use std::{env, fs::File, path::Path};

const PODCAST_TOMLS_DIR: &str = "../../podcasts/";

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

    let mut podcasts: Vec<PodcastToProcess> = Vec::new();
    for path in tomls {
        let podcasts_to_process: Vec<PodcastToProcess> =
            get_podcasts_from_toml(&path, &client).await?;

        podcasts.extend(podcasts_to_process);
    }

    for item in podcasts.iter() {
        info!("Processing podcast {}", item.rich_title);
        // Download audio to input/{item.podcast.unique_id}/{item.unique_id}.mp3
        let input_dir = Path::new("input/").join(&item.podcast.unique_id);
        fs::create_dir_all(&input_dir)?;
        let input_filepath = Path::new(&input_dir).join(&item.unique_id).join("mp3");

        let mut response = client
            .get(&item.audio_url)
            .send()
            .await?
            .error_for_status()?;
        let mut file = fs::File::create(&input_filepath)?;

        while let Some(chunk) = response.chunk().await? {
            file.write_all(&chunk)?;
        }

        // Call LLM on audio with no overrides
        let islands = get_content_chunks(&client, &input_filepath, None, None, None, None).await?;

        // Write new podcast to disk
        let output_dir = Path::new("output/").join(&item.podcast.unique_id);
        let output_filepath = Path::new(&input_dir).join(&item.unique_id).join("mp3");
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
        }
        info!("Finished processing podcast {}", item.rich_title);
    }
    Ok(())
}
