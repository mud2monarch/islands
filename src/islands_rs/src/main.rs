mod config;
mod llm;
use anyhow::{Context, Error};
use llm::{SetOfContentChunks, get_content_chunks, get_ffmpeg_command_from_chunks};
use log::{info, warn};
use reqwest::Client;
use rss::{Channel, Item};
use serde::Deserialize;
use std::io::BufReader;
use std::{env, fs::File, path::Path};

use crate::llm::ContentChunk;

const MODEL: &str = "google/gemini-3.8-flash";
const EFFORT: &str = "high";
const AUDIO_PATH: &str =
    "/Users/zach.wong/Downloads/Bloomberg_Surveillance_TV_November_25th_2026.mp3";

#[tokio::main]
async fn main() -> Result<(), Error> {
    env_logger::init();

    let file = File::open("../../../reference/surveillance/reference.rss")?;
    let feed = Channel::read_from(BufReader::new(file))?;

    let filter = Filter {
        mode: FilterMode::Any,
        rules: vec![FilterRule {
            field: FilterField::Title,
            operator: FilterContains::None,
            values: vec![
                String::from("Bloomberg Surveillance TV"),
                String::from("Single Best Idea"),
                String::from("The Money Show"),
            ],
        }],
    };

    let mut items_to_process: Vec<Item> = vec![];
    for item in feed.items.iter().take(10) {
        let title = item.title().unwrap_or("untitled");
        info!("Retrieved item {title}");
        let description = item.description().unwrap_or("Item has no description.");
        info!("Retrieved item {title} with description {description}.");

        let mut keep_item = false;
        for rule in filter.rules.iter() {
            let text = match rule.field {
                FilterField::Title => title,
                FilterField::Description => description,
            };
            for (i, v) in rule.values.iter().enumerate() {
                if text.contains(v) {
                    match rule.operator {
                        // if our rule is match ANY value, we keep the item
                        FilterContains::Any => {
                            keep_item = true;
                            break;
                        }
                        // if our rule is match NONE of the values, we do NOT keep the item
                        FilterContains::None => {
                            keep_item = false;
                            break;
                        }
                        // if our rule is match ALL of the values, we continue pessimistically until
                        // the final rule is matched.
                        FilterContains::All => {
                            if i == rule.values.len() - 1 {
                                keep_item = true;
                            }
                        }
                    }
                } else {
                    match rule.operator {
                        // if the text does NOT match, then we immediately break if we need to match
                        // ALL values
                        FilterContains::All => {
                            keep_item = false;
                            break;
                        }
                        // otherwise we keep going and test the other rules
                        _ => {}
                    }
                }
            }
            // we can have multiple rules.
            match filter.mode {
                // if we're trying to match ANY rule and we've done so, we
                // keep the item.
                FilterMode::Any => {
                    if keep_item {
                        break;
                    }
                }
                // if we're trying to match ALL rules and the latest rule has not passed then we
                // break with keep_item = false.
                FilterMode::All => {
                    if !keep_item {
                        break;
                    }
                }
            }
        }

        if keep_item {
            items_to_process.push(item.clone());
        } else {
            continue;
        }

        // Stopped here 11/28 8 PM ET.
        let Some(enclosure) = item.enclosure() else {
            warn!("Skipping {title} because it did not have an enclosure.");
            continue;
        };
        if !enclosure.mime_type().eq_ignore_ascii_case("audio/mpeg") {
            warn!(
                "Item {title} declared a media type of {}",
                enclosure.mime_type()
            );
        };

        let media_url = enclosure.url().trim();
        if media_url.is_empty() {
            warn!("Skipping {title} because its media url was empty.");
            continue;
        };

        // Download URL
    }

    // let client = Client::new();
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

#[derive(Deserialize, Debug)]
pub struct Filter {
    pub mode: FilterMode,
    pub rules: Vec<FilterRule>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum FilterMode {
    All,
    Any,
}

#[derive(Deserialize, Debug)]
pub struct FilterRule {
    pub field: FilterField,
    pub operator: FilterContains,
    pub values: Vec<String>,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum FilterField {
    Title,
    Description,
}

#[derive(Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum FilterContains {
    Any,
    None,
    All,
}
