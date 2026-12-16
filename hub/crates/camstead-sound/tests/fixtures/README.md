# Sound fixtures

Never sound from a home or anyone's camera (AGENTS.md rule 11).

| File | What | Source | Licence |
|---|---|---|---|
| `cry_8k.alaw` | 6 s of a newborn crying (9.0 s to 15.0 s of the original), mono 8 kHz G.711 A-law, raw: what an RTSP camera sends | "Crying newborn baby child 2.WAV" by the_yura, [Freesound 211528](https://freesound.org/people/the_yura/sounds/211528/), via [Wikimedia Commons "File:Crying newborn baby.ogg"](https://commons.wikimedia.org/wiki/File:Crying_newborn_baby.ogg) | CC0 1.0 (public domain dedication) |

Made with `ffmpeg -ss 9.0 -t 6.0 -i Crying_newborn_baby.ogg -ac 1 -ar 8000 -c:a pcm_alaw -f alaw cry_8k.alaw`
(2026-12-04). Loud-sound tests use tones generated in the tests themselves;
`tests/replay.rs` makes its noisy room (claps, a TV-level bed, a bang) in code.
