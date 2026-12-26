import base64
import csv
import json
import os
import sys
from collections.abc import Iterator
from concurrent.futures import FIRST_COMPLETED, Future, ThreadPoolExecutor, wait
from dataclasses import dataclass
from decimal import Decimal
from itertools import islice
from pathlib import Path
from tempfile import TemporaryDirectory

import requests
from dotenv import load_dotenv

HERE = Path(__file__).resolve().parent
EXAMPLES_DIR = HERE / "examples"
PROMPTS_DIR = HERE / "prompts"
RESULTS_PATH = HERE / "results.csv"
SCHEMA_PATH = HERE.parent / "islands_rs" / "src" / "islands_llm_schema.json"
OPENROUTER_URL = "https://openrouter.ai/api/v1/responses"

# An empty tuple selects every matching file in the corresponding directory.
EPISODE_FILES: tuple[str, ...] = ()
PROMPT_FILES: tuple[str, ...] = ("dec-25-v3_0.txt",)
# Optional direct MP3 URLs, keyed by the filename to save under examples/.
EPISODE_URLS: dict[str, str] = {}
# Each entry is (model, reasoning effort, runs per episode and prompt).
TEST_CONFIGS = (("google/gemini-helium", "high", 3),)
MAX_IN_FLIGHT = 30
OPENROUTER_TIMEOUT_SECONDS = 15 * 60
RESULT_COLUMNS = [
    "episode",
    "prompt",
    "model",
    "reasoning_effort",
    "run",
    "content_chunks",
    "cost_credits",
    "cached_input_tokens",
]


type ModelResponse = tuple[str, Decimal | None, int | None]


@dataclass(frozen=True)
class TestCase:
    episode: str
    prompt: str
    model: str
    effort: str
    run: int
    num_runs: int

    def label(self) -> str:
        return (
            f"{self.episode} | {self.prompt} | {self.model} ({self.effort}) "
            f"| run {self.run}/{self.num_runs}"
        )


def download_episode(path: Path, url: str) -> None:
    print(f"Downloading {path.name}", flush=True)
    with TemporaryDirectory(dir=path.parent) as temp_dir:
        temp_path = Path(temp_dir) / path.name
        with requests.get(url, stream=True, timeout=60) as response:
            response.raise_for_status()
            with temp_path.open("wb") as audio:
                for chunk in response.iter_content(chunk_size=1024 * 1024):
                    audio.write(chunk)
        temp_path.replace(path)


def call_model(
    api_key: str, model: str, effort: str, prompt: str, audio_b64: str, schema: dict
) -> ModelResponse:
    payload = {
        "model": model,
        "reasoning": {"effort": effort},
        "input": [
            {
                "role": "user",
                "content": [
                    {"type": "input_text", "text": prompt},
                    {
                        "type": "input_audio",
                        "input_audio": {"data": audio_b64, "format": "mp3"},
                    },
                ],
            }
        ],
        "text": schema,
    }
    response = requests.post(
        OPENROUTER_URL,
        headers={
            "Authorization": f"Bearer {api_key}",
            "X-OpenRouter-Cache": "false",
        },
        json=payload,
        timeout=OPENROUTER_TIMEOUT_SECONDS,
    )
    if not response.ok:
        raise ValueError(
            f"OpenRouter returned HTTP {response.status_code}: {response.text}"
        )

    result = response.json()
    if result.get("error"):
        raise ValueError(f"OpenRouter returned an error: {result['error']}")

    assistant_text = "".join(
        part["text"]
        for item in result.get("output", [])
        if item.get("type") == "message" and item.get("role") == "assistant"
        for part in item.get("content", [])
        if part.get("type") == "output_text"
    )
    usage = result.get("usage") or {}
    cost = usage.get("cost")
    cached_tokens = (usage.get("input_tokens_details") or {}).get("cached_tokens")
    return assistant_text, Decimal(str(cost)) if cost is not None else None, cached_tokens


def format_timestamp(seconds: int) -> str:
    if type(seconds) is not int or seconds < 0:
        raise ValueError(f"Expected a nonnegative integer timestamp, got {seconds!r}")
    hours, remainder = divmod(seconds, 3600)
    minutes, seconds = divmod(remainder, 60)
    return f"{hours:02d}:{minutes:02d}:{seconds:02d}"


def format_content_chunks(raw_json: str) -> str:
    if not raw_json:
        raise ValueError("OpenRouter returned no assistant text")
    try:
        chunks = json.loads(raw_json)["content_chunks"]
        if not isinstance(chunks, list):
            raise ValueError("Expected content_chunks to be a list")
        ranges = [
            f"  {format_timestamp(chunk['start_seconds'])} – "
            f"{format_timestamp(chunk['end_seconds'])}"
            for chunk in chunks
        ]
    except (KeyError, TypeError) as error:
        raise ValueError(
            "Expected content chunks with start_seconds and end_seconds"
        ) from error
    return "\n".join(ranges) if ranges else "  (none)"


def upgrade_results_header(path: Path) -> None:
    if not path.exists():
        return

    with path.open(newline="", encoding="utf-8") as old_results:
        reader = csv.reader(old_results)
        header = next(reader, None)
        if header is None or header == RESULT_COLUMNS:
            return
        if header != RESULT_COLUMNS[:-2]:
            raise ValueError(f"Unexpected CSV header in {path}")

        with TemporaryDirectory(dir=path.parent) as temp_dir:
            upgraded_path = Path(temp_dir) / path.name
            with upgraded_path.open("w", newline="", encoding="utf-8") as new_results:
                writer = csv.writer(new_results)
                writer.writerow(RESULT_COLUMNS)
                writer.writerows([*row, "", ""] for row in reader)
            upgraded_path.replace(path)


def test_cases(
    episodes: list[Path], prompts: list[tuple[str, str]]
) -> Iterator[tuple[TestCase, str, str]]:
    num_rounds = max((num_runs for _, _, num_runs in TEST_CONFIGS), default=0)
    for run in range(1, num_rounds + 1):
        active_configs = [
            (model, effort, num_runs)
            for model, effort, num_runs in TEST_CONFIGS
            if run <= num_runs
        ]
        for episode in episodes:
            audio_b64 = base64.b64encode(episode.read_bytes()).decode("ascii")
            for prompt_name, prompt in prompts:
                for model, effort, num_runs in active_configs:
                    case = TestCase(episode.name, prompt_name, model, effort, run, num_runs)
                    yield case, prompt, audio_b64


def run_tests(
    api_key: str, schema: dict, cases: Iterator[tuple[TestCase, str, str]]
) -> Iterator[tuple[TestCase, Future[ModelResponse]]]:
    with ThreadPoolExecutor(max_workers=MAX_IN_FLIGHT) as executor:
        pending: dict[Future[ModelResponse], TestCase] = {}
        while True:
            for case, prompt, audio_b64 in islice(cases, MAX_IN_FLIGHT - len(pending)):
                print(f"Starting {case.label()}", flush=True)
                future = executor.submit(
                    call_model, api_key, case.model, case.effort, prompt, audio_b64, schema
                )
                pending[future] = case

            if not pending:
                return

            completed, _ = wait(pending, return_when=FIRST_COMPLETED)
            for future in completed:
                yield pending.pop(future), future


def main() -> int:
    load_dotenv(HERE / ".env")
    api_key = os.getenv("OPENROUTER_API_KEY")
    if not api_key:
        sys.exit("Set OPENROUTER_API_KEY in the environment or prompt_testing/.env.")

    EXAMPLES_DIR.mkdir(exist_ok=True)
    for filename, url in EPISODE_URLS.items():
        if Path(filename).name != filename or Path(filename).suffix.lower() != ".mp3":
            sys.exit(f"Expected a plain MP3 filename in EPISODE_URLS: {filename}")
        path = EXAMPLES_DIR / filename
        if not path.exists():
            download_episode(path, url)

    episodes = (
        [EXAMPLES_DIR / name for name in EPISODE_FILES]
        if EPISODE_FILES
        else sorted(
            path
            for path in EXAMPLES_DIR.iterdir()
            if path.is_file() and path.suffix.lower() == ".mp3"
        )
    )
    prompt_paths = (
        [PROMPTS_DIR / name for name in PROMPT_FILES]
        if PROMPT_FILES
        else sorted(PROMPTS_DIR.glob("*.txt"))
    )
    if not episodes:
        sys.exit(f"Add an MP3 to {EXAMPLES_DIR} or configure EPISODE_URLS.")
    if not prompt_paths:
        sys.exit(f"Add a prompt text file to {PROMPTS_DIR}.")
    for episode in episodes:
        if not episode.is_file():
            sys.exit(f"Episode file does not exist: {episode}")

    prompts = [(path.name, path.read_text(encoding="utf-8")) for path in prompt_paths]
    schema = json.loads(SCHEMA_PATH.read_text(encoding="utf-8"))
    num_failures = 0
    total_cost = Decimal(0)
    responses_without_cost = 0

    upgrade_results_header(RESULTS_PATH)
    with RESULTS_PATH.open("a", newline="", encoding="utf-8") as results:
        writer = csv.writer(results)
        if results.tell() == 0:
            writer.writerow(RESULT_COLUMNS)

        for case, future in run_tests(api_key, schema, test_cases(episodes, prompts)):
            try:
                chunks, cost, cached_tokens = future.result()
                if cost is None:
                    responses_without_cost += 1
                else:
                    total_cost += cost
                cost_label = "unreported" if cost is None else f"{cost:f} credits"
                cache_label = "unreported" if cached_tokens is None else str(cached_tokens)
                print(
                    f"Finished {case.label()}\n"
                    f"Cost: {cost_label} | Cached input tokens: {cache_label}",
                    flush=True,
                )
                timestamps = format_content_chunks(chunks)
            except (requests.RequestException, ValueError) as error:
                print(f"Error for {case.label()}: {error}", file=sys.stderr, flush=True)
                num_failures += 1
                continue

            writer.writerow(
                [
                    case.episode,
                    case.prompt,
                    case.model,
                    case.effort,
                    case.run,
                    chunks,
                    cost,
                    cached_tokens,
                ]
            )
            results.flush()
            print(chunks)
            print(f"Content chunks (HH:MM:SS)\n{timestamps}", flush=True)

    print(f"Total reported cost: {total_cost:f} credits")
    if responses_without_cost:
        print(f"Responses without a reported cost: {responses_without_cost}")
    print(f"Results: {RESULTS_PATH}")
    return int(num_failures > 0)


if __name__ == "__main__":
    sys.exit(main())
