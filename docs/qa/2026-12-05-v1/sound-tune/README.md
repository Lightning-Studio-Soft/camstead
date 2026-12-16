# Sound alerts on a real Tapo C100: 84 pushes in 57 minutes (2026-12-05)

Evidence: a 57-minute Tapo soak (`docs/qa/2026-12-04-v1/tapo/`): the hub's
`events.json`, `hub.log`, and the sound of one 24/7 segment (61.6 s) and
two event clips (18.5 s, 21.9 s), kept out of git. No sound or picture from the soak is in git
(AGENTS.md rule 11); only the numbers below.

Settings during the soak: loud sounds and crying on, sensitivity 60,
then 50; Away mode. Noise was made on purpose (talk, a TV, clapping).

## What fired

- **All 84 were `sound` (loud by level); none was crying.** YAMNet's cry
  score was 0.00 in all 208 windows of the saved sound.
- **The room's quiet is A-law's smallest code.** Between sounds the C100
  sends the idle code (±8 of 32768, −72.3 dBFS): its microphone is gated.
  So the floor sits at −72.3 dBFS and the margin (6 to 30 dB by
  sensitivity) is always met; only the absolute level decides: −41.9 dBFS
  at 60, −39.9 at 50. That is why moving 60 to 50 changed nothing (18
  events in 11 minutes, then 66 in 38: 1.6 and 1.7 a minute).
- **What crossed it were short, sharp sounds.** Replaying the saved sound
  through the hub's own path (`cargo run -p camstead-sound --example
  replay -- <file.alaw> 50 <yamnet_class_map.csv>`) reproduces the hub's
  three events in the 24/7 minute to the second. Their loud runs last 0.2
  to 0.8 s, peaking at −15.8, −28.1 and −35.9 dBFS (block RMS); the event
  clips' at −25.4 and −20.1. The waveforms are real sound, not codec
  artefacts: a sharp onset (about 30 ms) and a decay over 0.3 to 0.5 s, energy mostly
  under 200 Hz as the camera delivers it, no single-sample clicks. YAMNet's
  top classes on them: "Heart sounds", "Heart murmur", "Whoosh", "Sound
  effect" (0.1 to 0.6), or "Silence" for the shortest. They were claps and knocks.
- **Talk and the TV mostly didn't count.** 66 of the 84 events lasted 10
  s (one loud run, then the 10 s hold); the longest lasted 24.6 s. Loud
  moments added up to about 94 s in 57 minutes (event time minus the
  holds). Talk or a TV over the threshold would have held events open for
  minutes. In the ~100 s of saved sound, YAMNet's "Speech" never scored
  over 0.00.
- **Spacing:** start to start, median 25.5 s (shortest 11.2 s, quarter
  13.5 s, three quarters 43.8 s, longest 151 s); 61 of 83 began within 30
  s of the previous one's end. Each was a new event and a push.
- **The camera's path is sound:** 8 kHz A-law is decoded by the ITU tables
  and taken to 16 kHz by linear interpolation (no energy over 4 kHz, which
  YAMNet's mel bands up to 7.5 kHz tolerate: the CC0 cry scores 0.7 to 1.0
  after the same path). dBFS is the RMS of a 100 ms block against full
  scale 1.0 (i16 32768): a full-scale sine reads −3 dBFS.

So the 84 were real sounds, detected as the settings say. What was wrong
was how they were grouped and how often they alerted.

## Fixes

| Commit | What | Effect on the soak's timeline |
|---|---|---|
| `1442849c` | A loud sound lasts until 30 s after the last loud moment (was 10 s), as Frigate's audio events do (`max_not_heard` 30 s) | 84 events → 36 |
| `e364ba1b` | `sound` and `cry` alert three times in a row per camera and kind, then once each 20 minutes (`AlertGate`, a token bucket). Push, mail and the live update's `notify` ask the same gate. Every event is still kept, recorded and sent to automations, MQTT and Home Assistant | 84 pushes → 5 (at 0, 151, 265, 1202, 2449 s) |

Why these numbers: three alerts let a real incident (glass, shouting, a
door) be followed for its first minutes; after that a noisy room costs
three an hour, and an hour of quiet gives all three back for the next
sound. 30 s joins rounds of claps and stop-start talk into one event
without making a lone sound's clip much longer.

**Thresholds unchanged.** What fired were real, short, sharp sounds,
which "Loud sounds" is for; a high-pass filter or a longer minimum would
have hidden the claps too. The app's helper texts stay true ("Higher hears
softer sounds"; with a gated mic "the room's usual quiet" is digital
silence, so any clear sound is well above it).

## Tests

- `camstead-sound` `tests/replay.rs`: five minutes of a synthetic room as
  a C100 sends it (8 kHz A-law, the gated quiet): rounds of claps every 25
  s for two minutes, a TV-level bed (−48 dBFS) for a minute, a lone clap,
  a door bang, then the CC0 cry. Through the hub's path with the real
  YAMNet: two loud sounds (at 11.0 s and 241.0 s) and one cry (291.5 s);
  the 10 s hold gave one loud sound per round of claps.
- `camstead-sound` detector: `sounds_that_come_back_within_the_hold_are_one_sound`.
- `camstead-core` `sound_detection`: the soak's 84 start times give 5
  alerts; buckets per camera and kind; the same event the same answer;
  an hour of quiet refills; a clock set back starts full.
- `camstead-hub` `tests/api.rs`
  `a_noisy_room_alerts_a_few_times_and_keeps_every_event`: in Away, five
  sound events notify `true, true, true, false, false`, a person event
  still does, one more after 20 minutes; all events kept.

## Not verified

- The C100 again with the new build. Worth checking then: talk at a few
  metres at 50 and at 100, and a TV at normal volume, read with the replay
  example.
- Cameras whose mic isn't gated (a hissing floor): the margin does work
  there; untested on real hardware here.
