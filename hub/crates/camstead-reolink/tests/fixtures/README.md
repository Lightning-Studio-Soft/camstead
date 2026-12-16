# Reolink NVR and Home Hub answers (fixtures)

No NVR or Home Hub was available when channels were built (2026-10-12), so
these are built, not recorded. Each file is a whole HTTPS API reply (the JSON
array the device sends) or a Baichuan body, in the shape these sources give:

| File | What | Shape from |
|---|---|---|
| `nvr_dev_info.json` | `GetDevInfo` of an 8-channel NVR (RLN8-410) | Reolink CGI API guide v8, `GetDevInfo`; reolink_aio `api.py` `map_host_json_response` (`exactType`, `type`, `channelNum`) |
| `nvr_channel_status.json` | `GetChannelstatus`: 3 cameras, 5 empty channels | reolink_aio `map_host_json_response` (`count`, `status[]`: `channel`, `name`, `online`, `typeInfo`, `uid`; names "0"/"1" ignored) |
| `nvr_ability.json` | `GetAbility`: the recorder's own abilities at the top, one `abilityChn` entry per channel | reolink_aio `api_version` and `construct_capabilities` (`ptzType`, `alarmAudio`, `floodLight`, `supportAi*`); the E1 Pro's recorded reply for the entry shape |
| `nvr_enc.json` | `GetEnc` of one channel (the fake sets `channel`) | the E1 Pro's recorded reply (`hub/crates/camstead-reolink/src/camera.rs` tests) |
| `hub_dev_info.json` | `GetDevInfo` of a Reolink Home Hub | as `nvr_dev_info.json`, with `HOMEHUB` (reolink_aio's `is_hub`) |
| `hub_channel_status.json` | `GetChannelstatus`: a Wi-Fi doorbell and a sleeping battery camera | reolink_aio (`sleep` per channel) |
| `hub_ability.json` | `GetAbility` with `battery` on the battery camera's channel | reolink_aio `construct_capabilities` (`battery`, `mdWithPir`) |
| `nvr_alarm_push.xml` | Baichuan cmd 33 for two channels at once | reolink_aio `baichuan.py` `_parse_xml` (`AlarmEventList`, `channelId`, `status`, `AItype`); the E1 Pro's pushes (`baichuan/events.rs` tests) |

Serials and UIDs are obviously fake (zeros, `FAKE`). Check them against a
real NVR or Home Hub when one is available
(`docs/qa/2026-10-12-reolink-channels/README.md`).

Recorded from a test Reolink Video Doorbell WiFi (D340W, firmware
v3.0.0.6460_2605211897; 2026-12-05, `docs/qa/2026-12-05-v1/reolink-doorbell`):

| File | What |
|---|---|
| `doorbell_ability.json` | `GetAbility`'s value: no `doorbellVersion`; `supportVisitorLoudspeaker`, `supportDoorbellLight`, `supportDingDongCtrl` on its channel |
| `doorbell_ai_state.json` | `GetAiState`'s value: people, vehicle, dog_cat; no `visitor` |
