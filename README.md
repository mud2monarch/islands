# Islands
Islands intelligently matches podcast mp3s against transcripts and reference clips and re-exports ad-free audio for personal use.

> [!IMPORTANT]
> The Python version works fully, but it's not very robust. See [Rewriting Islands](https://zachrwong.info/writing/rewriting-islands/).
> Rewrite is in-progress in `src/islands_rs`.

# To Do
- [x] Add SQLite state
- [x] Add RSS feed construction
- [x] ~~Add setup CLI~~
- [ ] Add all setup settings into env vars/.env.example.
  - [x] Redo initial setup
  - [ ] Incorporate prompt options
- [x] Use custom base domain for rss URL
- [x] Add more fulsome metadata and an image generator for the podcast metadata
- [x] Podcast should probably store Image?
- [x] Filter for uploaded podcasts on startup
- [x] Check UID and blake3 hash/hex use
- [x] check all date/time consistency
- [x] Migrate chrono to jiff

# Notes to self
ffmpeg usage:
`ffmpeg -ss 00:01:22 -t 00:00:10 -i US_Economic_Outlook_and_Bond_Signals.mp3 -c copy opening_jingle.mp3`

