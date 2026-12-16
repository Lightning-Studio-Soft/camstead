# Roborock vacuums' cameras: keys from its cloud, video on the LAN

Date: 2026-10-23. Status: accepted, under the decision on maker clouds
(2026-10-22: as many brands as can be reached with live view, each maker cloud
an opt-in exception; ADR 0060 for keys with video on the LAN). ADR 0060's
exception to rules 1 and 2, as Xiaomi's, eufy's and Vivint's.

## Context

Roborock's camera vacuums (S6 MaxV, S7 MaxV, S8 MaxV Ultra, Qrevo MaxV)
show their camera in Roborock's app over WebRTC. go2rtc's `roborock`
source (MIT) and python-roborock (Apache-2.0, behind Home Assistant's
integration) show how: Roborock's account gives the home's devices with
their local keys and `rriot` keys; the camera's commands are "1.0"
messages sealed with the device's local key on Roborock's MQTT broker;
the app's offer and the vacuum's answer and candidates go through those
commands; media is WebRTC, with Roborock's TURN offered
(`get_turn_server`). Sign-in is by a code Roborock emails (password
logins are fading). Nothing local carries the commands that's known to
work (python-roborock's local TCP channel is unverified for the camera).

## Decision

1. **ADR 0060's opt-in**, in Roborock's name ("Uses Roborock's servers to
   connect", off): off, nothing is sent; a stored camera without it never
   connects. The `roborock` preset is a sign-in with the opt-in
   (`signIn`, `makerCloud`), like Vivint's.
2. **The sign-in**: the account's email, then Roborock's emailed code
   (`maker_code_needed`, sent again as `makerCode`; the v1 calls), kept 15
   minutes for the account's other vacuums. The camera's pattern, when
   the owner drew one, as digits 1 to 9 in the password field: checked
   once, a wrong one held 30 minutes (the vacuum locks after a few).
3. **Kept**, as each camera's password (sealed in Phone only, ADR 0044):
   the account's token and `rriot` keys, the hub's client id, the
   vacuum's local key and the pattern's MD5 (`rr1.`). Never the code.
   The broker refusing them is `auth_failed`: signing in again asks for
   a new code.
4. **Only the camera's commands** (`rpc::CAMERA_METHODS`) are ever sent,
   refused in code before anything else could leave: never a command
   that moves, docks, cleans or drives the vacuum (the driver's tests check
   the fake saw nothing else). PTZ is refused: moving the camera moves
   the vacuum.
5. **Video on the home network only**: WebRTC with the hub's host
   candidate, no STUN or TURN, `get_turn_server` never asked, the
   vacuum's candidates and answer kept only on private addresses. Its
   commands cross Roborock's broker; its picture and sound never cross
   Roborock's relay. Sound from `start_voice_chat` (the microphone;
   nothing is played on the vacuum).
6. **On demand**, one preview per vacuum shared by every viewer; the
   Roborock app's viewer is left alone (the camera takes one), the hub's
   own left over is stopped; `stop_camera_preview` always after.
7. No events or pictures; the account's broker connection, open, is the
   vacuum's presence.

## Consequences

- A camera vacuum is watched from Camstead without its picture crossing
  Roborock's servers, when the hub and the vacuum share a network.
- Roborock sees each preview's commands; the vacuum may announce remote
  viewing (reviews say it does); a battery vacuum off its dock drains.
- Roborock's terms on unofficial apps apply; Roborock may change or block
  this, and its v1 sign-in calls may go (python-roborock prefers v4).
- Checked against a fake cloud, broker and vacuum only
  (`docs/qa/2026-10-23-more-sources`); never a real account or vacuum.
  Unverified: whether a vacuum accepts host candidates only (python-
  roborock's notes say home routers often need TURN; on one network they
  shouldn't), the trickled candidate's `sdpMid`, the broker taking the
  hub's client id, newer vacuums' protocols (`pv` other than "1.0" are
  refused), the sound's codec.
