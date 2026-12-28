use anyhow::{Context, Error};
use base64::Engine;
use log::{debug, error, info};
use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use std::fmt::{Display, Write};
use std::path::PathBuf;
use std::process::Command;
use std::{env, path::Path};

use crate::types::App;

const RESPONSES_API: &str = "https://openrouter.ai/api/v1/responses";
const MODEL: &str = "google/gemini-helium:floor";
const EFFORT: &str = "high";
const PATH_TO_PROMPT: &str = "src/islands_llm_prompt.txt";
const PATH_TO_LLM_SCHEMA: &str = "src/islands_llm_schema.json";
// Google Gemini currently accepts input audio of 100 MB
// We need to base64 encode which increases filesize by 33%.
const SAFE_LLM_INPUT_SIZE: u64 = 72_000_000;

pub async fn get_content_chunks(
    islands_app: &App,
    path_to_audio_file: &Path,
) -> Result<SetOfContentChunks, Error> {
    let openrouter_api_key: String =
        env::var("OPENROUTER_API_KEY").expect("Openrouter API key not set in .env file.");

    let model = islands_app
        .settings
        .model_override
        .as_deref()
        .unwrap_or(MODEL);
    let effort = islands_app
        .settings
        .effort_override
        .as_deref()
        .unwrap_or(EFFORT);
    let path_to_llm_prompt = islands_app
        .settings
        .path_to_prompt_override
        .as_deref()
        .unwrap_or(PATH_TO_PROMPT);
    let llm_prompt = std::fs::read_to_string(path_to_llm_prompt)?;

    let audio_b64 = if std::fs::metadata(path_to_audio_file)?.len() > SAFE_LLM_INPUT_SIZE {
        let path_to_analysis_audio = compress_audio_for_llm(path_to_audio_file)?;
        let audio_b64 = encode_audio_to_base64(&path_to_analysis_audio)?;
        std::fs::remove_file(path_to_analysis_audio)?;
        audio_b64
    } else {
        encode_audio_to_base64(path_to_audio_file)?
    };

    let input_items = json!({
            "role": "user",
            "content": [
                {"type": "input_text", "text": llm_prompt},
                {
                    "type": "input_audio",
                    "input_audio": {"data": audio_b64, "format": "mp3"},
                },
            ]
    });

    // sugar for writing large blocks of json in a json file
    let islands_schema: Value =
        serde_json::from_str(&std::fs::read_to_string(PATH_TO_LLM_SCHEMA)?)?;

    let payload = json!({
        "model": model,
        "reasoning": {
            "effort": effort,
        },
        "input": [input_items],
        "text": islands_schema
    });

    info!("Calling Openrouter on {}", path_to_audio_file.display());
    debug!("Calling Openrouter with {model} on {effort} reasoning.");
    let response = islands_app
        .http_client
        .post(RESPONSES_API)
        .bearer_auth(&openrouter_api_key)
        .json(&payload)
        .send()
        .await?;

    let full: OpenrouterFullResponse = {
        // Consider allowing error handling here
        match response.status() {
            StatusCode::OK => {
                debug!("Received 200 from Openrouter.");
                response.json().await?
            }
            status => {
                let body = response.text().await?;
                anyhow::bail!("Openrouter returned {status}: {body}");
            }
        }
    };

    let part: &OpenrouterMessageContent = full
        .output
        .iter()
        .find(|m| m.r#type == "message" && m.role.as_deref() == Some("assistant"))
        .and_then(|m| m.content.as_deref())
        .and_then(|m| m.iter().find(|p| p.r#type == "output_text"))
        .context("Response did not include an assistant message with output text.")?;

    let islands: SetOfContentChunks = serde_json::from_str(&part.text)?;
    debug!("Computed islands\n{}", islands);

    Ok(islands)
}

fn compress_audio_for_llm(path: &Path) -> Result<PathBuf, Error> {
    let output_filepath = path.with_extension("analysis.mp3");

    let mut command = Command::new("ffmpeg");
    command
        .arg("-i")
        .arg(path)
        .args([
            "-vn",
            "-y",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-c:a",
            "libmp3lame",
            "-b:a",
            "32k",
        ])
        .arg(&output_filepath);

    match command.status() {
        Ok(status) => {
            if status.success() {
                info!(
                    "Successfully compressed {} and wrote to {}",
                    path.display(),
                    output_filepath.display()
                );
                Ok(output_filepath)
            } else {
                match status.code() {
                    Some(code) => {
                        let err =
                            anyhow::anyhow!("FFmpeg failed to compress {}: {code}", path.display());
                        error!("{err}");
                        Err(err)
                    }
                    None => {
                        let err = anyhow::anyhow!(
                            "FFmpeg failed to compress {} because process was terminated via signal.",
                            path.display()
                        );
                        error!("{err}");
                        Err(err)
                    }
                }
            }
        }
        Err(err) => {
            error!("Failed to compress {} due to {err}", path.display());
            Err(err.into())
        }
    }
}

fn encode_audio_to_base64(path: &Path) -> Result<String, Error> {
    let file: Vec<u8> = std::fs::read(path)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(&file))
}

pub fn get_ffmpeg_command_from_chunks(
    podcast_location: &Path,
    chunks: &[ContentChunk],
    output_dir: &Path,
    output_filepath: &Path,
) -> Result<Command, Error> {
    info!(
        "Producing FFMPEG command for {} with {} chunks.",
        podcast_location
            .to_str()
            .context("path is not valid UTF-8")?,
        chunks.len()
    );
    std::fs::create_dir_all(output_dir)?;

    // We need to produce an ffmpeg argument for `-filter_complex` in the following form
    // (as an example splitting then joining three segments):
    //
    // [0:a:0]asplit=3[a0][a1][a2];
    // [a0]atrim=start=72:end=504,asetpts=PTS-STARTPTS[c0];
    // [a1]atrim=start=609:end=1038,asetpts=PTS-STARTPTS[c1];
    // [a2]atrim=start=1179:end=1546,asetpts=PTS-STARTPTS[c2];
    // [c0][c1][c2]concat=n=3:v=0:a=1[out]
    let num_chunks = chunks.len();
    let mut filter_graph = format!("[0:a:0]asplit={num_chunks}");
    for i in 0..num_chunks {
        write!(filter_graph, "[a{i}]").unwrap();
    }
    write!(filter_graph, ";").unwrap();
    for i in 0..num_chunks {
        write!(
            filter_graph,
            "[a{i}]atrim=start={}:end={},asetpts=PTS-STARTPTS[c{i}];",
            chunks[i].start_seconds, chunks[i].end_seconds
        )
        .expect(
            "writing to string should succeed; indices of chunks all between 0..chunks.len(), range exclusive",
        );
    }
    for i in 0..num_chunks {
        write!(filter_graph, "[c{i}]").unwrap();
    }
    write!(filter_graph, "concat=n={num_chunks}:v=0:a=1[out]").unwrap();
    debug!("Produced filter graph: {filter_graph}");

    let mut command = Command::new("ffmpeg");
    command
        .arg("-y")
        .arg("-i")
        .arg(podcast_location)
        .args(["-filter_complex", &filter_graph, "-map", "[out]"])
        .args(["-c:a", "libmp3lame", "-sample_fmt", "s32p"])
        .arg(output_filepath);

    debug!("Got command {:?}", command);
    Ok(command)
}

#[derive(Deserialize, Debug)]
pub struct OpenrouterFullResponse {
    pub output: Vec<OpenrouterMessage>,
}

#[derive(Deserialize, Debug)]
pub struct OpenrouterMessage {
    pub r#type: String,
    pub role: Option<String>,
    pub content: Option<Vec<OpenrouterMessageContent>>,
}

#[derive(Deserialize, Debug)]
pub struct OpenrouterMessageContent {
    pub r#type: String,
    pub text: String,
}

#[derive(Deserialize, Debug)]
pub struct SetOfContentChunks {
    pub content_chunks: Vec<ContentChunk>,
}

impl Display for SetOfContentChunks {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        writeln!(
            f,
            "Have SetOfContentChunks with length {}",
            self.content_chunks.len()
        )?;

        for chunk in &self.content_chunks {
            writeln!(
                f,
                "Chunk from {} seconds to {}",
                chunk.start_seconds, chunk.end_seconds
            )?;
        }

        Ok(())
    }
}

#[derive(Deserialize, Debug)]
pub struct ContentChunk {
    pub start_seconds: usize,
    pub end_seconds: usize,
}
