# Islands
Islands intelligently matches podcast mp3s against transcripts and reference clips and re-exports ad-free audio for personal use.

> [!IMPORTANT]
> The Python version works fully, but it's not very robust. See [Rewriting Islands](https://zachrwong.info/writing/rewriting-islands/).
> Rewrite is in-progress in `src/islands_rs`.

# To Do
- [x] Add SQLite state
- [ ] Add RSS feed construction
- [ ] Add setup CLI
- [ ] Add more fulsome metadata and an image generator for the podcast metadata
- [ ] Filter for uploaded podcasts on startup
- [ ] Check UID and blake3 hash/hex use
- [ ] Podcast should probably store Image?

# Notes to self
ffmpeg usage:
`ffmpeg -ss 00:01:22 -t 00:00:10 -i US_Economic_Outlook_and_Bond_Signals.mp3 -c copy opening_jingle.mp3`

# Chrono usage

`episode publish date`
config.rs#47: parse config. toml as a toml::value::Datetime (in PodcastCongig) then transform it into a chrono::NaiveDate.
    this is turned into a chrono::DateTime<Local> at 73.
config.rs#69: turn rss.Item.pub_date from a string into a chrono::DateTime
EpisodeForProcessing has pub_date which is a chrono::DateTime<Local>

So we need something that:
- toml::value::Datetime -> TYPE
- rss.Item.pub_date (RFC2822 string) -> TYPE
use jiff::ZonedDateTime

`Database ModifiedAt`
Using RFC 3339

