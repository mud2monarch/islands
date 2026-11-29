use std::path::Path;

use anyhow::{Context, Error};
use log::{info, warn};
use reqwest::Client;
use rss::{Channel, Item};
use serde::Deserialize;

use crate::types::PodcastToProcess;

pub fn filter_feed(feed: &Channel, filter: &Filter) -> Vec<Item> {
    let mut items_to_process: Vec<Item> = vec![];
    for item in feed.items.iter() {
        let title = item.title().unwrap_or("no title!");
        info!("Retrieved item {title}");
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
                        // no action needed; it's already true.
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
            continue;
        };
    }
    items_to_process
}

pub async fn prepare_podcasts_for_processing(
    podcast_toml: &Path,
    client: &Client,
) -> Result<Vec<PodcastToProcess>, Error> {
    let config: PodcastConfig = PodcastConfig::from_toml(podcast_toml)?;

    let body = client
        .get(&config.rss_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let feed = Channel::read_from(&body[..])?;

    let items_for_processing = if let Some(filter) = &config.filter {
        &filter_feed(&feed, filter)
    } else {
        feed.items()
    };

    let cutoff = if let Some(start_date) = &config.start_date {
        let date = start_date.date.context("start_date must include a date")?;
        Some(chrono::NaiveDate::from_ymd_opt(
            date.year.into(),
            date.month.into(),
            date.day.into(),
        ))
    } else {
        None
    };

    let mut podcasts: Vec<PodcastToProcess> = vec![];
    for item in items_for_processing {
        let title = item.title().unwrap_or("no title!");

        let Some(pub_date_string) = item.pub_date() else {
            warn!("Skipping {title} because no publication date found.");
            continue;
        };

        let pub_date =
            chrono::DateTime::parse_from_rfc2822(pub_date_string)?.with_timezone(&chrono::Local);
        // stopped here 11/29 12:21 AM
    }

    Ok(podcasts)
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
