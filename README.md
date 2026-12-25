# Islands
Islands intelligently matches podcast mp3s against transcripts and reference clips and re-exports ad-free audio for personal use.

> [!IMPORTANT]
> The Python version works fully, but it's not very robust. See [Rewriting Islands](https://zachrwong.info/writing/rewriting-islands/).
> Rewrite is in-progress in `src/islands_rs`.

# To Do
- [x] Add SQLite state
- [x] Add RSS feed construction
- [x] ~~Add setup CLI~~
- [x] Add all setup settings into env vars/.env.example.
  - [x] Redo initial setup
  - [x] Incorporate prompt options
- [x] Use custom base domain for rss URL
- [x] Add more fulsome metadata and an image generator for the podcast metadata
- [x] Podcast should probably store Image?
- [x] Filter for uploaded podcasts on startup
- [x] Check UID and blake3 hash/hex use
- [x] check all date/time consistency
- [x] Migrate chrono to jiff
- [x] Collect Podcasts efficiently
- [ ] Think about cleanup of R2 storage... 15 items per podcast?
- [ ] Add ad hoc runner