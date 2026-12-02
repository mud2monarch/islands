use std::{cmp::Ordering, path::Path};

use anyhow::{Context, Error};
use chrono::NaiveTime;
use log::{debug, info, warn};
use reqwest::Client;
use rss::{Channel, Item};
use serde::Deserialize;

use crate::types::{EpisodeStatus, EpisodeToProcess, Podcast};

pub async fn get_podcasts_from_toml(
    path_to_toml: &Path,
    client: &Client,
) -> Result<Vec<EpisodeToProcess>, Error> {
    info!(
        "Starting to parse TOML from {}",
        path_to_toml.to_str().context("path is not valid UTF-8")?
    );
    let config = PodcastConfig::from_toml(path_to_toml)?;

    info!("Downloading podcast RSS");
    let body = client
        .get(&config.rss_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let feed = Channel::read_from(&body[..])?;

    // Prepare podcast. Consider wrappping this in an abstraction.
    let last_build_date = if let Some(last_build_date) = feed.last_build_date() {
        Some(chrono::DateTime::parse_from_rfc2822(last_build_date)?.with_timezone(&chrono::Local))
    } else {
        None
    };
    let image_url = if let Some(image) = feed.image() {
        Some(image.url.clone())
    } else {
        None
    };
    let podcast_unique_id: String = config
        .rss_url
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();

    let podcast = Podcast {
        title: feed.title().to_string(),
        description: feed.description().to_string(),
        link: feed.link().to_string(),
        last_build_date,
        image_url,
        rss_url: config.rss_url.clone(),
        unique_id: podcast_unique_id,
    };

    // Prepare items
    let items_for_processing = if let Some(filter) = &config.filter {
        &filter_feed(&feed, filter)
    } else {
        feed.items()
    };

    let cutoff_date = if let Some(start_date) = &config.start_date {
        let date: toml::value::Date = start_date
            .date
            .context("start_date guaranteed to include a date after TOML parsing")?;
        chrono::NaiveDate::from_ymd_opt(date.year.into(), date.month.into(), date.day.into())
    } else {
        None
    };

    // Build list
    let mut podcasts: Vec<EpisodeToProcess> = vec![];
    for item in items_for_processing {
        let title = item.title().unwrap_or("no title!");

        let Some(pub_date_string) = item.pub_date() else {
            warn!("Skipping {title} because no publication date found.");
            continue;
        };
        let pub_date =
            chrono::DateTime::parse_from_rfc2822(pub_date_string)?.with_timezone(&chrono::Local);

        // If there's a start date filter, make that comparison.
        if let Some(cutoff_date) = cutoff_date {
            let cutoff_datetime = cutoff_date
                .and_time(NaiveTime::default())
                .and_local_timezone(chrono::Local)
                .earliest()
                .context("Timezone comes from Chrono itself.")
                .unwrap();
            // Item's date must be >= cutoff
            match pub_date.cmp(&cutoff_datetime) {
                Ordering::Less => {
                    debug!(
                        "Skipping {title} because it was published before parsed cutoff of {cutoff_date}."
                    );
                    continue;
                }
                _ => {}
            }
        }

        // Get all of the data needed for a PodcastToProcess
        let Some(enclosure) = item.enclosure() else {
            warn!("Skipping {title} because it did not have an enclosure.");
            continue;
        };
        if !enclosure.mime_type().eq_ignore_ascii_case("audio/mpeg") {
            warn!(
                "Item {title} declared a media type of {}. Optimistically attempting to process.",
                enclosure.mime_type()
            );
        };
        let media_url = enclosure.url().trim();
        if media_url.is_empty() {
            warn!("Skipping {title} because its media url was empty.");
            continue;
        };

        let unique_id: String = format!("{}{title}", pub_date.to_rfc3339())
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();

        podcasts.push(EpisodeToProcess {
            audio_url: media_url.to_string(),
            pub_date,
            rich_title: title.to_string(),
            podcast: podcast.clone(),
            unique_id,
            episode_status: EpisodeStatus::Parsed,
        });
    }

    info!(
        "Finished parsing {} with {} items",
        podcast.title,
        podcasts.len()
    );
    Ok(podcasts)
}

fn filter_feed(feed: &Channel, filter: &Filter) -> Vec<Item> {
    let mut items_to_process: Vec<Item> = vec![];
    for item in feed.items.iter() {
        let title = item.title().unwrap_or("no title!");
        debug!("Retrieved item {title}");
        let description = item.description().unwrap_or("no description!");

        let mut results: Vec<bool> = vec![];
        for rule in filter.rules.iter() {
            // We initialize based on logic for an empty array of values:
            // Any of the values are in the target? No.
            // All of the values are in the target? Yes.
            // None of the values are in the target? Yes.
            let mut rule_met = match rule.operator {
                FilterContains::Any => false,
                _ => true,
            };
            let text = match rule.field {
                FilterField::Title => title,
                FilterField::Description => description,
            };
            // Iterate through the values of each rule
            for v in rule.values.iter() {
                if text.contains(v) {
                    match rule.operator {
                        FilterContains::Any => {
                            rule_met = true;
                            break;
                        }
                        FilterContains::None => {
                            rule_met = false;
                            break;
                        }
                        // no action needed; already including.
                        FilterContains::All => {}
                    }
                } else {
                    match rule.operator {
                        FilterContains::All => {
                            rule_met = false;
                            break;
                        }
                        _ => {}
                    }
                }
            }
            results.push(rule_met);
        }

        // now evaluate whether the full filter condition is met
        let keep_item = match filter.mode {
            FilterMode::All => results.iter().all(|b| *b),
            FilterMode::Any => results.iter().any(|b| *b),
        };

        if keep_item {
            items_to_process.push(item.clone());
        } else {
            debug!(
                "Skipping {} because of filter condition",
                item.title().unwrap_or("no title!")
            );
            continue;
        };
    }
    items_to_process
}

#[derive(Deserialize, Debug)]
pub struct PodcastConfig {
    pub rss_url: String,
    pub start_date: Option<toml::value::Datetime>,
    pub filter: Option<Filter>,
}

impl PodcastConfig {
    pub fn from_toml(path: &Path) -> Result<Self, Error> {
        let toml_content = std::fs::read_to_string(path)?;
        let podcast: PodcastConfig = toml::from_str(&toml_content)?;

        Ok(podcast)
    }
}

#[derive(Deserialize, Debug)]
pub struct Filter {
    pub mode: FilterMode,
    pub rules: Vec<FilterRule>,
}

impl Filter {
    pub fn from_toml(path: &Path) -> Result<Self, Error> {
        let toml_content = std::fs::read_to_string(path)?;
        let podcast: PodcastConfig = toml::from_str(&toml_content)?;

        podcast
            .filter
            .context("Error: provided toml file had no filter.")
    }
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
