mod config;
mod llm;
mod types;
use crate::config::{
    Filter, FilterContains, FilterField, FilterMode, FilterRule, PodcastConfig, filter_feed,
};
use crate::llm::ContentChunk;
use anyhow::{Context, Error};
use llm::{SetOfContentChunks, get_content_chunks, get_ffmpeg_command_from_chunks};
use log::{info, warn};
use reqwest::Client;
use rss::{Channel, Item};
use serde::Deserialize;
use std::fs;
use std::io::{BufReader, Write};
use std::{env, fs::File, path::Path};

const MODEL: &str = "google/gemini-3.8-flash";
const EFFORT: &str = "high";
// const AUDIO_PATH: &str =
//     "/Users/zach.wong/Downloads/Bloomberg_Surveillance_TV_November_25th_2026.mp3";
const DIRTY_DIRR: &str = "output/dirty/";

#[tokio::main]
async fn main() -> Result<(), Error> {
    env_logger::init();
    let client = Client::new();

    let file = File::open("../../reference/surveillance/reference.rss")?;
    let feed = Channel::read_from(BufReader::new(file))?;

    let config =
        PodcastConfig::from_toml(Path::new("../../reference/surveillance/surveillance.toml"))?;

    let items_to_process = if let Some(filter) = &config.filter {
        filter_feed(&feed, filter)
    } else {
        feed.items().to_vec()
    };

    for item in items_to_process.iter().take(10) {
        let title = item.title().unwrap_or("no title!");
        println!("Got podcast {title}");
        //         let sanitized_title: String = title
        //             .to_ascii_lowercase()
        //             .chars()
        //             .filter(|c| !c.is_ascii_whitespace())
        //             .collect();
        //         let Some(enclosure) = item.enclosure() else {
        //             warn!("Skipping {title} because it did not have an enclosure.");
        //             continue;
        //         };
        //         if !enclosure.mime_type().eq_ignore_ascii_case("audio/mpeg") {
        //             warn!(
        //                 "Item {title} declared a media type of {}",
        //                 enclosure.mime_type()
        //             );
        //         };
        //         let media_url = enclosure.url().trim();
        //         if media_url.is_empty() {
        //             warn!("Skipping {title} because its media url was empty.");
        //             continue;
        //         };
        //
        //         let destination_path = Path::new(DIRTY_DIRR).join(sanitized_title);
        //         fs::create_dir_all(DIRTY_DIRR)?;
        //
        //         let mut response = client.get(media_url).send().await?.error_for_status()?;
        //         let mut file = fs::File::create(&destination_path)?;
        //
        //         while let Some(chunk) = response.chunk().await? {
        //             file.write_all(&chunk)?;
        //         }
    }

    // let islands =
    //     get_content_chunks(&client, AUDIO_PATH, Some(MODEL), Some(EFFORT), None, None).await?;
    // let islands = SetOfContentChunks {
    //     content_chunks: vec![
    //         ContentChunk {
    //             start_seconds: 70,
    //             end_seconds: 1000,
    //         },
    //         ContentChunk {
    //             start_seconds: 1050,
    //             end_seconds: 1600,
    //         },
    //     ],
    // };
    //
    // let status =
    //     get_ffmpeg_command_from_chunks(AUDIO_PATH, &islands.content_chunks, None)?.status()?;
    // if !status.success() {
    //     warn!("FFMPEG command for {AUDIO_PATH} failed with status code {status}.");
    // }
    // anyhow::ensure!(status.success(), "ffmpeg exited with {status}");

    Ok(())
}
