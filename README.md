# Islands
Islands intelligently matches podcast mp3s against transcripts and reference clips and re-exports ad-free audio for personal use.

> [!IMPORTANT]
> ~~The Python version works fully, but it's not very robust.~~ See [Rewriting Islands](https://zachrwong.info/writing/rewriting-islands/).
> ~~Rewrite is in-progress in `src/islands_rs`.~~
> As of Christmas Day 2026: this works fully in Rust and is v2 feature complete! Yay!!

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
- [x] Think about cleanup of R2 storage... 15 items per podcast?
- [x] Add ad hoc runner
- [x] Fix prompt consistency
- [ ] Add better logging
- [x] Add dry run
- [x] Bug: we delete episodes from Cloudflare after they've already been written in the RSS feed
- [ ] Bug: changing the TOML does not change the RSS feed or update past state
- [ ] Bug: dry run does not report episode deletions

# More AI
```
i'm struggling with the inconsistency here. can you use the test harness to iterate until on a v3 prompt + model + effort combination?

Goal: we have a new prompt "dec-25-v3_0.txt" that consistently parses content chunks. "Consistently" means it identifies content chunk boundaries +/- 5 seconds and does NOT have major failures that cut a content chunk up or leave the bulk of an ad in.

Process: Keep editing [@dec-25-v3_0.txt](file:///Users/zwong/repos/islands/src/prompt_testing/prompts/dec-25-v3_0.txt) and testing combinations of prompt + model + effort until you find it. You can use the new Helium model if you think that'll work better than Flash. Try at least 5 prompts with Flash or Helium before moving up to Neon or Carbon or Argon (I can't keep the models straight anymore).

My priority is accuracy/consistency then cost.

I've topped up my openrouter key with $30. keep going until you achieve consistency. any questions?
```
cost $9. 6.3 Astra high.
