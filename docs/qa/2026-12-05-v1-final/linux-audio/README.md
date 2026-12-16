# Linux with no sound server: live view plays, silent (2026-12-05)

Found in the v1 Linux pass (`../linux/README.md`, "Found, not fixed"): with
no PulseAudio or PipeWire reachable, opening live view stopped the Linux
app, and since the app reopens the last camera at start, it stopped again
at every launch.

No real camera: the cameras are `../linux/cameras.sh`'s
fake ONVIF cameras on test patterns (the `pattern` camera, FC-1 here,
sends a 1 kHz tone as G.711, so the camera has sound).

## The cause

flutter_webrtc's prebuilt `libwebrtc.so` makes its audio device module
(PulseAudio on Linux) when the plugin starts and opens it at the first
peer connection. `WebRtcVoiceEngine::Init` then checks it
(`media/engine/adm_helpers.cc:39`, `RTC_CHECK_EQ(0, adm->Init())`), and
with no server answering the process aborts (`SIGABRT`, exit 134):

```text
(audio_device_pulse_linux.cc:1667): failed to connect to PulseAudio sound server
# Fatal error in: ../media/engine/adm_helpers.cc, line 39
# Check failed: 0 == adm->Init() (0 vs. -1)
# Failed to initialize the ADM.
```

## What was weighed

| Option | Verdict |
|---|---|
| A video-only (receive-only) connection when there's no server | **Doesn't help**: the voice engine and its device check come with the first peer connection, whatever it negotiates. `integration_test/no_sound_test.dart` with `CHECK=false` (two local peers, video only) stops the process right after "creating a peer connection" |
| A flutter_webrtc setting on Linux | **None**: the plugin's factory takes no audio module; its field trials (`enableWARP`, `zeroPlayoutDelay`) don't touch audio, and libwebrtc has no audio-layer trial |
| A dummy audio module through the plugin's native code | **Not reachable**: `libwebrtc.so` (flutter-webrtc/libwebrtc) creates the module itself with `kPlatformDefaultAudio` and exports 77 symbols, none of them its audio module, so neither the plugin nor an interposed symbol can swap it. It would take patching and rebuilding `libwebrtc.so` (a full WebRTC build) and shipping our own copy |
| **A stand-in sound server, from the app** (chosen) | At start, a Linux asks libpulse for a server (the same lookup libwebrtc does, no autospawn). With none, the app serves a stand-in on a private unix socket (`$XDG_RUNTIME_DIR/camstead-sound-*/native`, made by mkdtemp, in its own isolate) and sets `PULSE_SERVER` before anything calls flutter_webrtc. It answers PulseAudio's handshake and server info and says "no such entity" to everything else, so libwebrtc's check passes and it finds no speaker. About 200 lines of Dart, no native patch, nothing changes where a server exists |

Live view then asks for video only and shows **"No sound on this
computer"** where Sound and Talk would be (the icon alone at large text,
its words on hover and for a screen reader). A server that comes back is
used from the next start.

## Results

| # | Check | How | Result | Shot |
|---|---|---|---|---|
| 1 | The bug, the real app | A release build without the fix started on a home whose last camera is FC-1, no sound server (`relaunch_all.sh`, `before-no-sound`) | **Aborts at launch**: the `adm_helpers.cc:39` lines above, exit 134 | |
| 2 | Video only isn't enough | `no_sound_test.dart` with `CHECK=false` (its first connection is video only), no server | the test process ends right after "creating a peer connection": "did not complete", exit 79 | |
| 3 | The fix, two local peers | `no_sound_test.dart`, no server, then with one | the check says no sound (then sound); video-only and video-with-audio offers and answers both complete; **All tests passed** both times | |
| 4 | First run, no server | `live.sh` run 1 (`no_sound_live_test.dart`): Welcome → This computer, FC-1 added, its live view | live plays (61 frames decoded at 4 s, 188 ten seconds later), the note shows, no Sound or Talk, the offer asked for video only | `shots/first_sound_off.jpg` |
| 5 | Started again, no server | `live.sh` run 2, the same home | the cameras page opens FC-1's live view by itself; plays (57 → 185 frames), the note | `shots/restarted_sound_off.jpg` |
| 6 | Started again, a server back | `live.sh` run 3 (PulseAudio with a null sink) | Sound shows; tapped, unmuted: **518 audio packets** received; video plays (59 → 235 frames) | `shots/restarted_sound_on.jpg` |
| 7 | The real app started again, no server | `relaunch_all.sh`, `fixed-no-sound` (release build with the fix) | **still running after 30 s**, FC-1 live with the note; log: `[sound] no sound server: live plays video only` | `shots/relaunch_no_sound.jpg` |
| 8 | The real app started again, a server back | `relaunch_all.sh`, `fixed-sound` | still running after 30 s; PulseAudio has the app's playback stream (`application.name = "WEBRTC VoiceEngine"`, not corked, not muted) | `shots/relaunch_sound.jpg` |

Run 6 first failed on a separate bug: tapping Sound on a computer threw
`MissingPluginException(enableSpeakerphone)` (flutter_webrtc has no
loudspeaker call off phones). Fixed; the rerun passed.

Tests: `test/core/platform/pulse_stand_in_test.dart` (the handshake, the
server info for protocols 14 and 35, errors, split and joined frames, a
real unix socket from its isolate), `linux_sound_test.dart` (server, none,
a failing check, a failing stand-in), `live_cubit_test.dart` (video only
in SD and HD, Sound and Talk do nothing), `no_sound_live_golden_test.dart`
(the note in lagoon, lagoon night and sunrise at 1x and 2x; the note,
icon-only at large text, Sound and Talk with sound) and
`webrtc_connection_test.dart` (Sound on with no loudspeaker call).

## Windows and macOS

Not tested there, and libwebrtc's Windows
and macOS audio code wasn't read for this. The same check
(`adm_helpers.cc`, shared code) runs on every platform, so any machine
whose audio module can't initialise would stop the same way. The
difference is likely smaller there: Linux's module fails when no server
answers, while a computer with no speaker plugged in still has its
system audio service. Worth one try each: a Windows with the Windows
Audio service stopped, a Mac with no output device. The stand-in runs on
Linux only.

## Limits

- Headless (Xvfb), with PulseAudio's null sink for "a server back"; no
  PipeWire machine was tried. PipeWire serves PulseAudio's socket too, so
  the check finds it the same way.
- A server that starts while the app runs is used from the next start
  (libwebrtc keeps the connection it made).
- If the stand-in can't start (no writable runtime folder), the app logs
  it and live view would still stop the app; not seen.
- `PULSE_SERVER` is set for the whole process, so clips (libmpv) on such
  a machine reach the stand-in too; it refuses their playback stream, so
  they should play silent as with no server. Not checked: no clip was
  played in these runs.

## Reproduce

From the repository root, after `cargo build -p camstead-onvif --example
fake_onvif_camera` in `hub/` and `app/tool/build_native.sh linux`:

```sh
Q=docs/qa/2026-12-05-v1-final/linux-audio
NO_SOUND=1 $Q/test.sh $Q/private/check-off.log no_sound_test.dart --dart-define=CHECK=false  # the bug
$Q/test.sh $Q/private/fixed-nosound.log no_sound_test.dart          # no server
NO_SOUND= $Q/test.sh $Q/private/fixed-sound.log no_sound_test.dart  # a server
nix develop .#rust -c app/tool/lock.sh desktop-hub $Q/live.sh       # runs 1, 2, 3
# two release bundles (fvm flutter build linux --release) copied to
# $Q/private/bundle-before (without the fix) and $Q/private/bundle-fixed, then:
nix develop .#rust -c app/tool/lock.sh desktop-hub $Q/relaunch_all.sh
```

`test.sh` runs one integration test in `headless.sh`'s session, which now
takes `NO_SOUND=1` to leave its PulseAudio out. Ports: the desktop hub
8443 and UDP 8555, the cameras 18454 to 18467.

## Gates

- `cd app && make check` (in `nix develop .#desktop`): analyze "No issues found!", tests "05:43 +2954: All tests passed!".
- `hub/` and `cloud/` weren't changed.
