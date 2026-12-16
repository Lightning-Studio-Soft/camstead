# Cloud AI on Claude Haiku 5.5: descriptions, a daily summary and Ask

Date: 2026-12-04. Status: **accepted** (2026-12-04, for v1 at $14.99). Built
in the cloud (`cloud/crates/ai`, crate `camstead-cloud-ai`; `contracts/ai.md`)
and the app. Off in a cloud until `/camstead/<env>/ai/enabled` is `true` and
the key resolves. The `ai` entitlement on a plan is ADR 0118's.

## Context

- People want to know *what* happened ("a person at the porch"), not just
  "motion". A capable hub can caption events itself, free and local (ADR 0113,
  the hub's own `camstead-ai` crate). Phone hubs, small hubs and older
  hardware can't, and a summary of the day or a question about a week of
  events needs a bigger model than a hub runs.
- Alert pictures are sealed end to end (ADR 0019): the cloud can't read them.
  Describing an event in the cloud means the hub must send the frames some
  other way.
- Rule 1 (local first) and ADR 0026: the hub and the self-hosted helper never
  depend on the cloud. Cloud AI is an extra on top of that.

## Decisions

1. **Model and API.** Claude Haiku 5.5 (`claude-haiku-5-5`) on the Claude
   API, `anthropic-version: 2026-10-21`, called over plain HTTPS from Rust
   (`reqwest`; there is no Rust SDK). `output_config.effort` is `low`
   everywhere. Captions use structured outputs (a JSON schema); the system
   prompts carry `cache_control`. A `refusal` stop reason is a normal
   outcome: the event keeps its alert and gets no caption; Ask answers a
   plain "can't help with that". 429 and 5xx retry with `retry-after` (at
   most 20 s), then answer `unavailable`.
2. **Three features, one entitlement.** `ai` on the owner's plan turns on:
   - a one-line **description** per event (`POST /v1/ai/events`, from the
     hub, synchronous);
   - a **daily summary** per home ("Today"), on the Message Batches API at
     half price, from an hourly job (`functions/ai-summary`): today's from
     local noon, refreshed at most every 3 hours while events come in,
     yesterday's finished once after midnight;
   - **Ask**: questions about the account's own described events of the
     last 30 days, through two read-only tools (`search_events`, `count_events`). The
     app keeps the conversation; the cloud keeps none of it.
3. **Pictures.** When the owner turns AI
   on for a home, that hub sends the alert frames it already makes (at most
   3, long edge at most 1280 px; the hub sends 640 px) to our cloud **over
   TLS, not sealed end to end**, for description only. The cloud passes
   them to the Claude API in memory and never stores them; only the caption
   and the event's metadata are kept. Homes with AI off keep sealed
   pictures and send nothing. The switch's one-line note says so.
4. **Two sources, one line.** An event caption is `{text, source: hub |
   cloud}`. When both exist the app shows the cloud's; otherwise the one it
   has, on the same line of the event tile.
5. **Push text.** The description goes into the alert's text only when it
   is back within the push's latency budget; otherwise the push goes out as
   before and the description shows in history.
6. **Per-home switch, owner only.** `PUT /v1/ai/homes/{hubId}`; on without
   the plan is `403 plan_required`. A hub asks `POST /v1/ai/hub` and caches
   the answer for 10 minutes at most; it sends frames only when `enabled`
   (switch on, plan has `ai`, server has a key).
7. **Keeping and forgetting.** Captions and summaries live 30 days
   (DynamoDB TTL), usage counters 400 days (billing questions); account
   deletion removes all of it (`AiHooks`, through auth-api).
8. **Caps.** Per account and UTC day: **500 descriptions**, **50
   questions**, and a **spend ceiling** across everything (from each reply's
   `usage`, priced on Haiku 5.5's card). Past any of them,
   descriptions answer `capped` and questions `429 rate_limited` until UTC
   midnight. The spend ceiling bounds the worst month whatever the frames or
   the model's output length. Summaries: at most 5 a day per home
   plus yesterday's, 400 event lines at most each (the rest as a count).
9. **Where it runs.** The routes are in the `relay-api` Lambda (hub-signed
   and signed-in routes, like the relay); the summary job is its own
   Lambda on an hourly EventBridge schedule. The key is SSM
   `/camstead/<env>/anthropic/api_key` unless `AnthropicKeyParameter` names
   another; without it every route answers
   `ai_unavailable` and hubs are told to send nothing. Cloud AI also stays off
   until SSM `/camstead/<env>/ai/enabled` is `true` (off by default in dev and
   prod); while off, `GET /v1/ai` says
   `available: false` and the app hides the plan tab, the upsell and the
   settings page. The self-hosted
   helper doesn't serve these routes.
10. **Crate name.** The cloud crate is `camstead-cloud-ai`, so it doesn't
    clash with the hub's `camstead-ai`.

## Costs

What a description costs is mostly its pictures: an image is ⌈w/28⌉ × ⌈h/28⌉
tokens (Anthropic's Vision page), so a 640×360 frame is 299 tokens and a
1280×720 frame 1,196. That's why the hub sends 640 px. Batches cost half, which
is why the daily summary uses them.

The caps are set so that an account that reaches all of them every day still
costs less than its plan brings in after the store's fee. `usage` is recorded
per account and day (`AIUSE#`), so the estimates behind them are checked
against real use.

## Rejected

- **Sealed frames with the key handed to the cloud per event**: the same trust
  as TLS with more moving parts.
- **Video clips**: far more tokens and bytes; three frames describe an alert
  well enough.
- **Synchronous summaries**: twice the price for something read a few times a
  day.
- **Keeping conversations in the cloud**: nothing gained; the app holds the
  last 6 turns.

## Note, 2026-12-14: which key a cloud uses

Every environment reads its own `/camstead/<env>/anthropic/api_key`, so
Anthropic's console shows that cloud's spend by itself, with its own limit.
The parameter's name is the template's `AnthropicKeyParameter`
(`ANTHROPIC_KEY_PARAM` in `relay-api` and `ai-summary`), which `make deploy`
passes; the two Lambdas may read only that one parameter. Without the key a
deploy with AI switched on stops with a message. Decision 9's switch is
unchanged: Cloud AI runs only when `/camstead/<env>/ai/enabled` is `true` as
well, and the key isn't read while it's off.
