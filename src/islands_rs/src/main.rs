mod config;
mod database;
mod processing;
mod rss;
mod types;
use crate::config::get_episodes_from_toml;
use crate::database::{
    get_all_completed_episodes, get_podcast_uid_map, init_db, mark_episode_uploaded,
    update_episode_status,
};
use crate::processing::{get_content_chunks, get_ffmpeg_command_from_chunks};
use crate::rss::build_rss_feed;
use crate::types::{
    App, EpisodeForProcessing, EpisodeStatus, IslandsSettings, Podcast, RunMode,
    generate_episode_object_key,
};
use anyhow::{Context, Error, Result, bail};
use aws_sdk_s3::primitives::ByteStream;
use jiff::fmt::rfc2822::DateTimePrinter;
use jiff::{Timestamp, ZonedDateTime};
use log::{debug, error, info, warn};
use rusqlite::Connection;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::{env, fs};

pub(crate) const PRINTER: DateTimePrinter = DateTimePrinter::new();

#[tokio::main]
async fn main() -> Result<(), Error> {
    let islands_app = initialize_islands().await?;

    init_db(&islands_app.conn)?;
    let uploaded_episode_keys = get_all_completed_episodes(&islands_app.conn)?;

    // Get all podcast TOMLs and parse them
    let mut tomls = Vec::new();
    for entry in std::fs::read_dir(&islands_app.settings.tomls_dir)? {
        let entry = entry?;
        let path = entry.path();

        if !entry.file_type()?.is_file() || !path.extension().is_some_and(|ext| ext == "toml") {
            continue;
        }

        tomls.push(path);
    }

    match &islands_app.settings.run_mode {
        RunMode::Adhoc(target_path) => {
            tomls.retain(|path| path == target_path);
            if tomls.is_empty() {
                bail!(
                    "Ran in dry mode but couldn't find toml at {}",
                    target_path.display()
                );
            };
        }
        _ => {}
    }

    let mut episodes: Vec<EpisodeForProcessing> = Vec::new();
    for path in tomls {
        match get_episodes_from_toml(&islands_app, &path).await {
            Ok(eps) => episodes.extend(eps),
            Err(e) => error!("Skipping TOML at {} due to error -- {e:#}", path.display()),
        };
    }

    // Get all podcasts for use in RSS writing later on
    let mut podcasts = HashMap::<String, Podcast>::new();
    if islands_app.settings.write_all_rss {
        for episode in &episodes {
            let podcast = &episode.podcast;
            if !podcasts.contains_key(&podcast.uid) {
                podcasts.insert(podcast.uid.clone(), podcast.clone());
            }
        }
    };

    // Filter out already-uploaded episodes from episodes to be processed.
    episodes.retain(|episode| {
        let key = generate_episode_object_key(&episode.podcast.uid, &episode.episode_uid);
        !uploaded_episode_keys.contains(&key)
    });

    match islands_app.settings.run_mode {
        RunMode::Dry => {
            for item in episodes {
                println!("===== Results of Dry Run =====");
                println!(
                    "From podcast {} would have processed episode '{}'",
                    item.podcast.title, item.rich_title
                );
            }
            return Ok(());
        }
        _ => {}
    }

    for item in &mut episodes {
        info!("Processing episode {}", item.rich_title);
        if !podcasts.contains_key(&item.podcast.uid) {
            podcasts.insert(item.podcast.uid.clone(), item.podcast.clone());
        }

        let filename = format!("{}.mp3", &item.episode_uid);
        // Download audio to input/{item.podcast.unique_id}/{item.unique_id}.mp3
        let podcast_input_dir = Path::new(&islands_app.settings.input_dir).join(&item.podcast.uid);
        fs::create_dir_all(&podcast_input_dir)?;
        let input_filepath = podcast_input_dir.join(&filename);

        let mut response = islands_app
            .http_client
            .get(&item.audio_url)
            .send()
            .await?
            .error_for_status()?;
        let mut file = fs::File::create(&input_filepath)?;

        while let Some(chunk) = response.chunk().await? {
            file.write_all(&chunk)?;
        }

        update_episode_status(
            &islands_app.conn,
            &EpisodeStatus::Downloaded,
            &item.episode_uid,
        )?;
        item.episode_status = EpisodeStatus::Downloaded;

        // Call LLM on audio
        let islands = match get_content_chunks(&islands_app, &input_filepath).await {
            Ok(islands) => islands,
            Err(e) => {
                warn!("Failed to process {} via Openrouter.", item.rich_title);
                error!("got error {}", e);
                continue;
            }
        };
        // Write processed episode to disk
        let podcast_output_dir =
            Path::new(&islands_app.settings.output_dir).join(&item.podcast.uid);
        let output_filepath = podcast_output_dir.join(&filename);
        let status = get_ffmpeg_command_from_chunks(
            &input_filepath,
            &islands.content_chunks,
            &podcast_output_dir,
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
            update_episode_status(
                &islands_app.conn,
                &EpisodeStatus::Processed,
                &item.episode_uid,
            )?;
            item.episode_status = EpisodeStatus::Processed;

            info!("Successfully processed podcast {}", item.rich_title);
            debug!("Saved podcast to {}", &output_filepath.display());
        }

        let mp3_bytes_len = std::fs::metadata(&output_filepath)?.len();

        // Upload new podcast to R2
        let body = ByteStream::from_path(&output_filepath).await?;
        // Use this key generator whenever uploading to r2 or downloading from r2
        let object_key = generate_episode_object_key(&item.podcast.uid, &item.episode_uid);

        islands_app
            .r2_client
            .put_object()
            .bucket(&islands_app.settings.r2_bucket_name)
            .key(&object_key)
            .body(body)
            .send()
            .await?;

        mark_episode_uploaded(&islands_app.conn, &mp3_bytes_len, &item.episode_uid)?;
        item.episode_status = EpisodeStatus::Uploaded;

        if islands_app.settings.cleanup_local {
            fs::remove_file(&input_filepath)?;
            fs::remove_file(&output_filepath)?;
        }

        info!(
            "Successfully saved podcast {} to object storage at {}",
            item.rich_title, object_key,
        );
    }

    // Cleanup r2
    // I think this is logically correct but maybe not the best user experience?
    // But actually I do think this is fine and atomic because at this point we have uploaded everything
    // And when we build rss feed it reads from sqlite db, not from anything in-memory
    // So if the program exited after this step we could re-run it and we'd still have the feed as we want it
    if islands_app.settings.cleanup_object_storage {
        let podcasts: Vec<Podcast> = podcasts.clone().into_values().collect();
        cleanup_r2(&islands_app, podcasts).await?;
    }

    for (_, podcast) in &podcasts {
        let channel = build_rss_feed(&islands_app, &podcast)?;
        let mut xml = Vec::new();
        channel.pretty_write_to(&mut xml, b' ', 2)?;

        let slug = podcast
            .title
            .split_whitespace()
            .take(5)
            .map(|word| {
                word.chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .collect::<String>()
            })
            .collect::<String>();
        let filename = format!("{slug}-{}.xml", &podcast.uid[0..8]);

        islands_app
            .r2_client
            .put_object()
            .bucket(&islands_app.settings.r2_bucket_name)
            .key(&filename)
            .body(ByteStream::from(xml))
            .send()
            .await?;

        info!("Wrote RSS feed to object storage at {filename}");
    }

    // write podcast map
    let podcast_uids = get_podcast_uid_map(&islands_app.conn)?;
    let podcast_uid_map = podcast_uids
        .into_iter()
        .map(|pair| format!("{} = {} \n", pair.0, pair.1))
        .collect::<String>();
    islands_app
        .r2_client
        .put_object()
        .bucket(&islands_app.settings.r2_bucket_name)
        .key("podcast_uid_map.txt")
        .body(ByteStream::from(podcast_uid_map.into_bytes()))
        .send()
        .await?;

    Ok(())
}

async fn initialize_islands() -> Result<App> {
    dotenvy::dotenv().ok();
    env_logger::init();

    // Get env vars
    let r2_bucket_name =
        env::var("BUCKET_NAME").expect("Object storage bucket name not set in .env");
    let public_bucket_root =
        env::var("PUBLIC_BUCKET_ROOT").expect("Public bucket root not set in .env");

    let cleanup_local = env_bool("CLEANUP_LOCAL", true);
    let cleanup_object_storage = env_bool("CLEANUP_OBJECT_STORAGE", true);
    let write_all_rss = env_bool("WRITE_ALL_RSS", false);
    let reprocess_images = env_bool("REPROCESS_IMAGES", false);
    let tomls_dir = env::var("TOMLS_DIR").unwrap_or(String::from("tomls/"));
    let input_dir = env::var("INPUT_DIR").unwrap_or(String::from("input/"));
    let output_dir = env::var("OUTPUT_DIR").unwrap_or(String::from("output/"));
    let system_tz = env::var("SYSTEM_TZ").unwrap_or(String::from("America/New_York"));
    // These are set to defaults in processing.rs.
    let model_override = env::var("MODEL_OVERRIDE").ok();
    let effort_override = env::var("EFFORT_OVERRIDE").ok();
    let path_to_prompt_override = env::var("PATH_TO_PROMPT_OVERRIDE").ok();

    // Setup connections/clients
    let conn =
        Connection::open("islands_rs.db").expect("Failed to open connection to islands_rs.db");

    let http_client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15 * 60))
        .build()
        .expect("Failed to build Reqwest HTTP Client");
    let r2_bucket_url =
        env::var("BUCKET_ENDPOINT_URL").expect("Object storage bucket URL not set in .env");
    let r2_access_key_id =
        env::var("ACCESS_KEY_ID").expect("Object storage access key ID not set in .env");
    let r2_secret_access_key =
        env::var("SECRET_ACCESS_KEY").expect("Object storage secret access key not set in .env");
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
    let r2_client = aws_sdk_s3::Client::new(&r2_config);

    let args: Vec<_> = std::env::args().skip(1).collect();
    let run_mode: RunMode = match args.as_slice() {
        [] => RunMode::Normal,
        [command, target] => {
            if command == "adhoc" {
                let target_path = PathBuf::from(target);
                RunMode::Adhoc(target_path)
            } else {
                warn!("didn't recognize passed commands: {command} {target}.");
                RunMode::Normal
            }
        }
        [command] => {
            if command == "dry" {
                RunMode::Dry
            } else {
                warn!("didn't recognize passed command: {command}.");
                RunMode::Normal
            }
        }
        _ => anyhow::bail!(
            "Unsupported arguments passed to islands. Did you mean to use environment variables?"
        ),
    };

    let islands_app = App {
        settings: IslandsSettings {
            cleanup_local,
            cleanup_object_storage,
            write_all_rss,
            reprocess_images,
            r2_bucket_name,
            public_bucket_root,
            tomls_dir,
            input_dir,
            output_dir,
            model_override,
            effort_override,
            path_to_prompt_override,
            system_tz,
            run_mode,
        },
        conn,
        http_client,
        r2_client,
    };

    Ok(islands_app)
}

/// Small helper to look for env setting or fallback to default.
fn env_bool(name: &str, default: bool) -> bool {
    // if no value in env then return default
    let Ok(value) = env::var(name) else {
        return default;
    };

    match value.to_ascii_lowercase().parse::<bool>() {
        Ok(value) => value,
        Err(_) => {
            warn!("Failed to parse valid bool for {name}: {value}. Using {default}.");
            default
        }
    }
}

async fn cleanup_r2(islands_app: &App, podcasts: Vec<Podcast>) -> anyhow::Result<()> {
    for podcast in podcasts {
        info!("Cleaning up {}", podcast.title);
        if podcast.r2_retain == 0 {
            continue;
        }

        let mut stmt = islands_app.conn.prepare(
            "
        SELECT
            podcast_uid,
            episode_uid,
            title,
            pub_date,
            last_modified_at
        FROM episodes
        WHERE status in ('uploaded')
        and podcast_uid = ?1
        ",
        )?;
        let rows = stmt
            .query_map([&podcast.uid], |row| {
                let podcast_uid: String = row.get("podcast_uid")?;
                let episode_uid: String = row.get("episode_uid")?;
                let key = generate_episode_object_key(&podcast_uid, &episode_uid);
                let title: String = row.get("title")?;
                let pub_date_string: String = row.get("pub_date")?;
                let last_modified_at_string: String = row.get("last_modified_at")?;

                Ok((key, title, pub_date_string, last_modified_at_string))
            })?
            .collect::<Result<Vec<_>, rusqlite::Error>>()?;

        let system_tz = jiff::tz::TimeZone::get(&islands_app.settings.system_tz)?;
        let mut objects: Vec<EpisodeObject> = rows
        .into_iter()
        .map(|row| -> Result<EpisodeObject> {
            let key = row.0;
            let title = row.1;

            let pub_date_string = row.2;
            let pub_date: ZonedDateTime = jiff::fmt::rfc2822::parse(&pub_date_string).with_context(||{
                format!("Parsing pub_date_string as rfc2822 for {pub_date_string:?} for episode {title} at {key}.")
            })?;

            let last_modified_at_string = row.3;
            let last_modified_at_ts: Timestamp = last_modified_at_string.parse().with_context(|| {
                format!("Parsing last_modified_at as rfc3339 for {last_modified_at_string:?} for episode {title} at {key}.")
            })?;
            let last_modified_at = last_modified_at_ts.to_zoned_datetime(system_tz.clone());

            Ok(EpisodeObject {
                key,
                title,
                pub_date,
                last_modified_at,
            })
        })
        .filter_map(|result| match result {
            Ok(obj) => Some(obj),
            Err(e) => {
                warn!("Skipping episode during object storage cleanup due to error. {e:#}");
                None
            }
        })
        .filter(|object| {
            match Path::new(&object.key).extension().and_then(|ext| ext.to_str()) {
                Some(extension) => {
                    if extension == "mp3" {
                        true
                    } else {
                        error!("Skipping {} because found extension {extension}", object.key);
                        false
                    }
                },
                None => {
                    error!("Failed to find file extension for {}.", object.key);
                    false
                }
            }
        })
        .collect();

        // Order by pub_date descending then last_modified_at descending
        objects.sort_by(|a, b| {
            b.pub_date
                .cmp(&a.pub_date)
                .then_with(|| b.last_modified_at.cmp(&a.last_modified_at))
        });

        for discard in objects.iter().skip(podcast.r2_retain) {
            info!("deleting {}.", discard.title);
            match islands_app
                .r2_client
                .delete_object()
                .bucket(&islands_app.settings.r2_bucket_name)
                .key(&discard.key)
                .send()
                .await
            {
                Ok(_) => {
                    info!("Cleaned up {} from object storage.", discard.key);
                    let episode_uid = Path::new(&discard.key)
                        .file_prefix()
                        .and_then(|pref| pref.to_str())
                        .expect("built key from podcast_uid/episode_uid.mp3 with helper function.");

                    update_episode_status(
                        &islands_app.conn,
                        &EpisodeStatus::Deleted,
                        &episode_uid,
                    )?;
                }
                Err(e) => {
                    error!(
                        "Tried to delete {} but failed with error. {e:#}.",
                        discard.key
                    )
                }
            }
        }
    }
    Ok(())
}

struct EpisodeObject {
    pub key: String,
    pub title: String,
    pub pub_date: ZonedDateTime,
    pub last_modified_at: ZonedDateTime,
}
