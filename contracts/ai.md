# Cloud AI (ADR 0116)

Optional and hosted only. When the home's owner turns it on, the hub sends up
to three small frames per event. The cloud asks Claude Haiku 5.5 for a
one-line caption, keeps only the caption and the event's metadata, and later
uses those for a daily summary and "Ask". The self-hosted helper doesn't serve
these routes. Fixtures are in [`fixtures/ai/`](fixtures/ai/), and the shapes
recorded from the Claude API are in [`fixtures/ai/anthropic/`](fixtures/ai/anthropic/).
Errors use the usual `{ "error": { "code", "message" } }` body.

## Captions: one line, two sources

An event caption is `{ "text", "source": "hub" | "cloud", "tags"? }`
([`hub_caption.json`](fixtures/ai/hub_caption.json)). `tags` is optional and
holds any of `person`, `vehicle`, `animal` and `package`.

- **`hub`**: written by a capable hub itself (free, local;
  ADR 0113). The hub API carries it on the event as `Event.ai.caption`
  (`contracts/hub-api.md` "Local AI", ADR 0113).
- **`cloud`**: written by Cloud AI.

When an event has both, the app shows the cloud caption. Otherwise it shows
the one it has, on the same line of the event tile.

## Hub → cloud (hub-signed, `contracts/push.md` §signature)

The hub decides (2026-12-10): it asks `POST /v1/ai/hub` and sends frames
only while the owner's switch on the hub is on (`hub-api.md` `PUT
/v1/ai/cloud`), the camera's AI switch is on and the helper is https. An
`enabled: true` here is needed but never enough. Answers over 64 KiB are
refused.

| Route | Body | Answer |
|---|---|---|
| `POST /v1/ai/hub` | `{}` | `HubAiState` ([`hub_state.json`](fixtures/ai/hub_state.json)) |
| `POST /v1/ai/events` | `DescribeRequest` ([`describe_request.json`](fixtures/ai/describe_request.json)) | `DescribeResponse` ([`describe_response.json`](fixtures/ai/describe_response.json)) |

- **The hub describes scenes, not events** (ADR 0123; hubs after 1.0.6).
  The events of one moment (started within 1.5 s on one camera) are one
  request, for its most telling event: ring, person, pet, vehicle, motion.
  *First kinds* (`visitor`, `person`, `pet`, `package`, `cry`) always go,
  except the same kind again within 30 s. *Busy kinds* (`vehicle`,
  `motion`, `sound`) go when the camera had no busy moment in the last
  2 minutes, or its last description is 15 minutes old. The owner may
  narrow it per camera (`describe`, `hub-api.md` `PUT /v1/cameras/{id}/ai`).
- `also` (optional, at most 4): ids of the moment's other events. They share
  the caption: `GET /v1/ai/captions` answers it for each of them. They count
  once, as the described event, in today's use, the summary and Ask.
- `skipped` (optional): `{ "motion": 12, "vehicle": 3 }`, this camera's
  events by kind that weren't sent since its last request that got through.
  The summary and Ask count them, at the time of this event; they aren't
  descriptions and cost nothing. At most 16 kinds, each up to 100,000.
- Both are additive: an older cloud ignores them (only `eventId` gets the
  caption), an older hub leaves them out (each event is its own request).
- A hub sends no frames unless `enabled` was true when it last asked (cache it
  for 10 minutes at most, a `false` for a minute, and neither past a plan
  change: `homes.md` §9). `enabled` is true only when all of these hold: the
  owner turned AI on for this home, the owner's plan has `ai`, and the server
  has a key.
- Frames are base64 JPEGs, 1 to `maxFrames` (3) per event, at most
  `maxFrameBytes` (200 KiB) each, with the long edge at most `maxFrameEdge`
  (1280 px; 640 px is enough). They are the alert pictures **before** sealing
  (ADR 0019) and travel only over TLS. The cloud never stores them.
- `status`:
  - `described`: `caption` is set.
  - `off`: AI is off, or the hub isn't linked.
  - `not_entitled`: the owner's plan has no Cloud AI.
  - `capped`: the account used the day's descriptions or AI spend of its
    plan ("Today's limits" below), or, for a busy kind, their part of it
    ([`describe_response_capped.json`](fixtures/ai/describe_response_capped.json)).
  - `refused`: the model declined these pictures.
  - `unavailable`: there is no key, `ai/enabled` isn't `true`, or the API
    is down.

  Every status except `described` leaves the alert exactly as it was.
- Body limit 1 MiB. Rate-limited per hub.

## Today's limits (ADR 0123)

They come from the account's plan (`plans.md`), per UTC day:

| Plan | Descriptions | Questions | AI spend |
|---|---|---|---|
| Cloud AI | 500 | 50 | $0.30 |
| Cloud AI Max (not on sale yet) | 2,000 | 200 | $0.50 |

**Busy kinds** (`vehicle`, `motion`, `sound`) may use at most 60 % of the
day's descriptions and 60 % of its spend; the rest is kept for the other
kinds. The cloud decides from `kind`, so it holds for older hubs too. A plan
changed during the day counts at once, with what the day already used.

## The app (signed in)

| Route | Body / query | Answer |
|---|---|---|
| `GET /v1/ai` | | `AiStatus` ([`status.json`](fixtures/ai/status.json)) |
| `PUT /v1/ai/homes/{hubId}` | `AiHomeUpdate` ([`home_update.json`](fixtures/ai/home_update.json)) | `AiHome` |
| `GET /v1/ai/captions` | `hubId`, `since` (RFC 3339; 7 days at most) | `CaptionList` ([`captions.json`](fixtures/ai/captions.json)) |
| `GET /v1/ai/summary` | `hubId`, `day` (`YYYY-MM-DD`, the home's local day; default today) | `Summary` ([`summary.json`](fixtures/ai/summary.json), [`summary_none.json`](fixtures/ai/summary_none.json)) |
| `POST /v1/ai/chat` | `ChatRequest` ([`chat_request.json`](fixtures/ai/chat_request.json)) | `ChatAnswer` ([`chat_answer.json`](fixtures/ai/chat_answer.json)) |

- **`available`** (in `AiStatus`): the cloud offers Cloud AI now. True only
  when the Claude key is stored and SSM `ai/enabled` is `true` (off by default
  in dev and prod; `AI_ENABLED=true` on the local server). While it is false
  the app shows no Cloud AI plan tab, no upsell, no settings page and no
  per-home switch; hubs are told to send nothing.
- **`usage`** (in `AiStatus`): today's use and limits. `described` of
  `describedCap`, of which `busyDescribed` of `busyCap` on busy kinds;
  `questions` of `questionCap`; `resetsAt`, when the day starts over (the next
  UTC midnight). `limitReached`: nothing more is described today, by count or
  by spend (so it can be true under `describedCap`); see
  [`status_limit.json`](fixtures/ai/status_limit.json). An account without
  Cloud AI gets that plan's limits. An older cloud leaves out `busyDescribed`,
  `busyCap`, `resetsAt` and `limitReached`.
- **Homes:** only the hub's owner can switch AI. Turning it on without the
  plan returns `403 plan_required`. `utcOffsetMinutes` (±840) sets which local
  day the summary covers. The app sends it with every switch.
- **Summary `state`:**
  - `ready`: `text` is set.
  - `pending`: written within the hour, through the Message Batches API.
  - `none`: nothing to sum up.

  Today's summary is written from local noon and refreshed at most every
  3 hours when new events arrive. Yesterday's is finished once after midnight.
  A summary covers only the owner's own described events and is read only by
  the account it was written for: a hub that changes hands starts over.
- **Ask:**
  - The question is at most 500 characters.
  - `history` holds the 6 previous turns at most, alternating and starting
    with the user, each turn at most 2,000 characters. The app keeps the
    conversation; the cloud keeps none of it.
  - An account gets its plan's questions per UTC day. `questionsLeft` counts
    down. Past the limit, or the day's AI spend, the answer is `429 rate_limited` with `Retry-After` set to
    UTC midnight.
  - Answers come only from the account's own described events in the last
    30 days, through two read-only tools.
  - `eventIds` lists the events the answer looked at, up to 20.
- **Errors:**
  - `401` when signed out;
  - `403 plan_required` when the plan has no `ai`;
  - `403 not_hub_owner` when the hub isn't yours;
  - `503 ai_unavailable` when there is no key, `ai/enabled` isn't `true`, or
    the API is down. The app
    shows a one-line offline state.

## Keeping and forgetting

- A described event keeps its hub, camera, kind, time, caption, `also` and
  `skipped` for 30 days (DynamoDB TTL). It never keeps frames.
- Summaries are kept for 30 days.
- Usage counters are kept for 400 days, for billing questions.
- Deleting the account removes all of it (`AiHooks`).
- Turning AI off stops new descriptions. What was already described expires
  on schedule.
