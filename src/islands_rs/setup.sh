#!/usr/bin/env bash
set +x
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"

if [[ -L .env || ( -e .env && ! -f .env ) ]]; then
    printf 'Setup needs a regular .env file in %s.\n' "$PWD" >&2
    exit 1
fi

if [[ ! -t 0 ]]; then
    printf 'Open a terminal and run this script there so you can enter your keys privately.\n' >&2
    exit 1
fi

printf 'Islands setup\n\n' >&2
if ffmpeg -version >/dev/null 2>&1; then
    printf 'FFmpeg is already installed.\n' >&2
elif [[ "$(uname -s)" == Darwin ]] && command -v brew >/dev/null; then
    printf 'Installing FFmpeg with Homebrew.\n' >&2
    brew install ffmpeg
elif command -v apt-get >/dev/null; then
    printf 'Installing FFmpeg with APT. Your system may ask for your password.\n' >&2
    apt_command=(apt-get)
    if [[ "$EUID" -ne 0 ]]; then
        if ! command -v sudo >/dev/null; then
            printf 'Ask your system administrator to install FFmpeg, then rerun setup.\n' >&2
            exit 1
        fi
        apt_command=(sudo apt-get)
    fi
    "${apt_command[@]}" update
    "${apt_command[@]}" install ffmpeg
else
    printf 'Install FFmpeg using your system package manager, then rerun setup.\n' >&2
    exit 1
fi

if ! ffmpeg -version >/dev/null 2>&1; then
    printf 'Setup could not run FFmpeg. Make sure ffmpeg -version works in this terminal, then rerun setup.\n' >&2
    exit 1
fi

umask 077
printf '\nPaste each value and press Enter. Key values stay hidden as you type.\n' >&2
printf 'Press Ctrl-C to cancel. Setup saves after you finish all prompts.\n\n' >&2

settings=()
prompt_setting() {
    local name=$1 label=$2 kind=$3 value
    if [[ -f .env ]] && grep -Eq "^[[:space:]]*(export[[:space:]]+)?${name}[[:space:]]*=" .env; then
        printf '%s already has an entry in .env. Keeping it.\n' "$name" >&2
        return
    fi

    while true; do
        printf '%s: ' "$label" >&2
        if [[ "$kind" == secret ]]; then
            IFS= read -r -s value || exit 1
            printf '\n' >&2
        else
            IFS= read -r value || exit 1
        fi
        if [[ -z "$value" || "$value" == *[[:space:]]* ]]; then
            printf 'Paste a value without spaces and try again.\n' >&2
            continue
        fi
        if [[ "$kind" == url ]]; then
            if [[ "$value" != https://?* ]]; then
                printf 'Enter the full URL starting with https://.\n' >&2
                continue
            fi
            while [[ "$value" == */ ]]; do
                value=${value%/}
            done
            if [[ "$value" != https://?* ]]; then
                printf 'Include the host name after https://.\n' >&2
                continue
            fi
        fi

        # Escape characters that dotenvy interprets inside double quotes.
        value=${value//\\/\\\\}
        value=${value//\"/\\\"}
        value=${value//\$/\\\$}
        settings+=("$name=\"$value\"")
        return
    done
}

prompt_setting OPENROUTER_API_KEY 'OpenRouter API key' secret
prompt_setting ACCESS_KEY_ID 'Object storage access key ID' secret
prompt_setting SECRET_ACCESS_KEY 'Object storage secret access key' secret
prompt_setting BUCKET_NAME 'Object storage bucket name' text
prompt_setting BUCKET_ENDPOINT_URL 'Object storage S3 API URL (for uploads)' url
prompt_setting PUBLIC_BUCKET_ROOT 'Public bucket URL (for podcast playback)' url

if [[ -z "${settings[0]+set}" ]]; then
    printf '\nAll six settings already have entries in .env.\n' >&2
    exit 0
fi

temporary_env=$(mktemp .env.setup.XXXXXX)
trap 'rm -f -- "$temporary_env"' EXIT
if [[ -f .env ]]; then
    cat .env > "$temporary_env"
    printf '\n' >> "$temporary_env"
fi
printf '%s\n' "${settings[@]}" >> "$temporary_env"
mv -f -- "$temporary_env" .env
printf '\nSaved the new settings in %s/.env.\n' "$PWD" >&2
