//! Cloud AI's decisions (ADR 0116): who may use it, the caps, and the
//! description pipeline. Routes (`routes.rs`), Ask (`chat.rs`) and the
//! summary job (`summary.rs`) call in here.

use std::collections::BTreeMap;
use std::sync::Arc;

use camstead_domain::ai::{
    AiHome, AiHomeUpdate, AiLimits, AiStatus, AiUsage, Caption, CaptionList, CaptionSource,
    DescribeRequest, DescribeResponse, DescribeStatus, EVENT_DAYS, EventCaption, HubAiState,
    MAX_ALSO, MAX_FRAME_BYTES, MAX_FRAME_EDGE, MAX_FRAMES, MAX_SKIPPED, MAX_SKIPPED_KINDS, Summary,
    SummaryState, busy_kind,
};
use camstead_plans::HubOwners;
use camstead_platform::clock::Clock;
use camstead_platform::error::{ApiError, ErrorCode};
use chrono::{DateTime, Duration, FixedOffset, TimeZone, Utc};

use crate::access::AiAccess;
use crate::anthropic::{AiError, Anthropic};
use crate::frames;
use crate::prompts::{self, EventNote};
use crate::store::{AiEvent, AiStore, Counted, DayUsage, HomeAi};

pub struct AiService {
    pub store: Arc<dyn AiStore>,
    pub owners: Arc<dyn HubOwners>,
    pub access: Arc<dyn AiAccess>,
    /// `None`: no API key on this server; everything answers unavailable.
    pub anthropic: Option<Arc<dyn Anthropic>>,
    pub clock: Arc<dyn Clock>,
}

pub fn utc_day(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%d").to_string()
}

pub fn offset(minutes: i32) -> FixedOffset {
    FixedOffset::east_opt(minutes.clamp(-14 * 60, 14 * 60) * 60)
        .unwrap_or_else(|| FixedOffset::east_opt(0).expect("zero offset"))
}

/// `YYYY-MM-DD HH:MM` in the home's time.
pub fn local_time(ms: i64, minutes: i32) -> String {
    offset(minutes)
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

/// The home's local day of `t`, and its bounds in epoch ms.
pub fn local_day(t: DateTime<Utc>, minutes: i32) -> (String, i64, i64) {
    let local = t.with_timezone(&offset(minutes));
    let day = local.date_naive();
    let start = day
        .and_hms_opt(0, 0, 0)
        .and_then(|d| offset(minutes).from_local_datetime(&d).single())
        .map(|d| d.timestamp_millis())
        .unwrap_or(0);
    (
        day.format("%Y-%m-%d").to_string(),
        start,
        start + 86_400_000,
    )
}

/// The next UTC midnight: when the day's limits start over.
pub fn next_midnight(t: DateTime<Utc>) -> DateTime<Utc> {
    let tomorrow = t + Duration::days(1);
    tomorrow
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .map_or(tomorrow, |d| d.and_utc())
}

/// Seconds to it (the caps' `Retry-After`).
pub fn to_midnight(t: DateTime<Utc>) -> u64 {
    (next_midnight(t) - t).num_seconds().max(1) as u64
}

/// The other events of the request's moment, each once.
fn also_of(req: &DescribeRequest) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for id in &req.also {
        if *id != req.event_id && !out.contains(id) && out.len() < MAX_ALSO {
            out.push(id.clone());
        }
    }
    out
}

/// What the hub skipped, bounded.
fn skipped_of(req: &DescribeRequest) -> BTreeMap<String, u32> {
    req.skipped
        .iter()
        .map(|(kind, n)| (prompts::label(kind, 32), (*n).min(MAX_SKIPPED)))
        .filter(|(kind, n)| !kind.is_empty() && *n > 0)
        .take(MAX_SKIPPED_KINDS)
        .collect()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

impl AiService {
    pub fn available(&self) -> bool {
        self.anthropic.is_some()
    }

    fn api(&self) -> Result<&Arc<dyn Anthropic>, ApiError> {
        self.anthropic
            .as_ref()
            .ok_or_else(|| ApiError::new(ErrorCode::AiUnavailable))
    }

    /// The home's switch, when it is on for its current owner.
    async fn live_home(&self, hub_id: &str) -> Result<Option<(HomeAi, String)>, ApiError> {
        let Some(owner) = self.owners.owner_of(hub_id).await? else {
            return Ok(None);
        };
        Ok(self
            .store
            .home(hub_id)
            .await?
            .filter(|h| h.enabled && h.account == owner)
            .map(|h| (h, owner)))
    }

    /// `POST /v1/ai/hub`: may this hub send frames?
    pub async fn hub_state(&self, hub_id: &str) -> Result<HubAiState, ApiError> {
        let enabled = match self.live_home(hub_id).await? {
            Some((_, owner)) => self.available() && self.access.has_ai(&owner).await?,
            None => false,
        };
        Ok(HubAiState {
            enabled,
            max_frames: MAX_FRAMES as u32,
            max_frame_bytes: MAX_FRAME_BYTES as u32,
            max_frame_edge: MAX_FRAME_EDGE,
        })
    }

    /// `POST /v1/ai/events`: describes one event's frames. Never fails the
    /// hub's alert: every outcome is a status. The frames live only in
    /// this call; what's kept is the metadata and the caption.
    pub async fn describe(
        &self,
        hub_id: &str,
        req: &DescribeRequest,
    ) -> Result<DescribeResponse, ApiError> {
        if !valid_id(&req.event_id)
            || !valid_id(&req.camera_id)
            || !req.also.iter().all(|id| valid_id(id))
        {
            return Err(ApiError::bad_request("Invalid event or camera id"));
        }
        let jpegs = frames::decode(&req.frames).map_err(ApiError::bad_request)?;
        let answer = |status| {
            Ok(DescribeResponse {
                status,
                caption: None,
            })
        };
        let Some((home, owner)) = self.live_home(hub_id).await? else {
            return answer(DescribeStatus::Off);
        };
        let Some(limits) = self.access.limits(&owner).await? else {
            return answer(DescribeStatus::NotEntitled);
        };
        let now = self.clock.now();
        let day = utc_day(now);
        let mut event = AiEvent {
            hub_id: hub_id.to_string(),
            account: owner.clone(),
            event_id: req.event_id.clone(),
            camera_id: req.camera_id.clone(),
            camera_name: prompts::label(&req.camera_name, 64),
            kind: prompts::label(&req.kind, 32),
            at_ms: req.at.timestamp_millis(),
            caption: None,
            tags: vec![],
            also: also_of(req),
            skipped: skipped_of(req),
            expires: now.timestamp() + EVENT_DAYS * 86_400,
        };
        let Some(api) = self.anthropic.as_ref() else {
            self.store.add_event(&event).await?;
            return answer(DescribeStatus::Unavailable);
        };
        // By its kind, so part of the day is kept for people whatever the
        // hub's version (ADR 0123 §4).
        let busy = busy_kind(&event.kind);
        let counted = Counted::Described { busy };
        // Reserved before the call (a conditional add), so parallel events
        // never pass the cap; given back if the call fails.
        if self
            .store
            .reserve(&owner, &day, counted, &limits)
            .await?
            .is_none()
        {
            self.store.add_event(&event).await?;
            return answer(DescribeStatus::Capped);
        }
        let body = prompts::describe_request(
            &jpegs,
            &EventNote {
                camera_name: &event.camera_name,
                kind: &event.kind,
                local_time: &local_time(event.at_ms, home.utc_offset_minutes),
            },
        );
        drop(jpegs);
        let (status, usage) = match api.messages(&body).await {
            Ok(m) => {
                let status = match m.stop() {
                    "end_turn" | "stop_sequence" => match prompts::parse_description(&m.text()) {
                        Some((text, tags)) => {
                            event.caption = Some(text);
                            event.tags = tags;
                            DescribeStatus::Described
                        }
                        None => DescribeStatus::Unavailable,
                    },
                    "refusal" => {
                        tracing::info!(hub = %hub_id, category = ?m.stop_details.as_ref().and_then(|d| d.get("category")), "ai description refused");
                        DescribeStatus::Refused
                    }
                    other => {
                        tracing::warn!(hub = %hub_id, stop = other, "ai description stopped early");
                        DescribeStatus::Unavailable
                    }
                };
                (status, Some(m.usage))
            }
            Err(e) => {
                match &e {
                    AiError::Rejected(..) => tracing::error!(error = %e, "ai description rejected"),
                    AiError::Unavailable(_) => {
                        tracing::warn!(error = %e, "ai description unavailable")
                    }
                }
                (DescribeStatus::Unavailable, None)
            }
        };
        match usage {
            Some(u) => {
                let mut d = DayUsage::default();
                d.tokens(&u, false);
                if busy {
                    d.busy_nano_usd = d.nano_usd;
                }
                self.store.add_usage(&owner, &day, &d).await?;
            }
            None => self.store.release(&owner, &day, counted).await?,
        }
        self.store.add_event(&event).await?;
        Ok(DescribeResponse {
            status,
            caption: event.caption.map(|text| Caption {
                text,
                source: CaptionSource::Cloud,
                tags: event.tags,
            }),
        })
    }

    pub async fn require_owner(&self, account: &str, hub_id: &str) -> Result<(), ApiError> {
        if !valid_id(hub_id) {
            return Err(ApiError::bad_request("Invalid hub id"));
        }
        if self.owners.owner_of(hub_id).await?.as_deref() != Some(account) {
            return Err(ApiError::new(ErrorCode::NotHubOwner));
        }
        Ok(())
    }

    pub async fn usage_view(&self, account: &str) -> Result<AiUsage, ApiError> {
        let now = self.clock.now();
        let day = utc_day(now);
        let u = self.store.usage(account, &day).await?;
        // Without the plan: what Cloud AI would give.
        let l = self
            .access
            .limits(account)
            .await?
            .unwrap_or(AiLimits::CLOUD_AI);
        Ok(AiUsage {
            day,
            described: u.described,
            described_cap: l.descriptions,
            busy_described: u.busy_described,
            busy_cap: l.busy_descriptions(),
            questions: u.questions,
            question_cap: l.questions,
            resets_at: next_midnight(now),
            limit_reached: !u.allows(Counted::Described { busy: false }, &l),
        })
    }

    /// The homes this account owns now, with their switches.
    pub async fn owned_homes(&self, account: &str) -> Result<Vec<HomeAi>, ApiError> {
        let mut out = vec![];
        for h in self.store.homes_of(account).await? {
            if self.owners.owner_of(&h.hub_id).await?.as_deref() == Some(account) {
                out.push(h);
            }
        }
        Ok(out)
    }

    /// `GET /v1/ai`.
    pub async fn status(&self, account: &str) -> Result<AiStatus, ApiError> {
        Ok(AiStatus {
            entitled: self.access.has_ai(account).await?,
            available: self.available(),
            homes: self
                .owned_homes(account)
                .await?
                .into_iter()
                .map(|h| AiHome {
                    hub_id: h.hub_id,
                    enabled: h.enabled,
                    utc_offset_minutes: h.utc_offset_minutes,
                })
                .collect(),
            usage: self.usage_view(account).await?,
        })
    }

    /// `PUT /v1/ai/homes/{hubId}`: on needs the plan; off always works.
    pub async fn set_home(
        &self,
        account: &str,
        hub_id: &str,
        update: &AiHomeUpdate,
    ) -> Result<AiHome, ApiError> {
        self.require_owner(account, hub_id).await?;
        if update.enabled && !self.access.has_ai(account).await? {
            return Err(ApiError::new(ErrorCode::PlanRequired));
        }
        let old = self.store.home(hub_id).await?;
        let minutes = update
            .utc_offset_minutes
            .or(old.as_ref().map(|h| h.utc_offset_minutes))
            .unwrap_or(0);
        if !(-14 * 60..=14 * 60).contains(&minutes) {
            return Err(ApiError::bad_request("Invalid UTC offset"));
        }
        let home = HomeAi {
            hub_id: hub_id.to_string(),
            account: account.to_string(),
            enabled: update.enabled,
            utc_offset_minutes: minutes,
            updated_ms: self.clock.now_millis(),
        };
        self.store.put_home(&home).await?;
        tracing::info!(hub = %hub_id, enabled = home.enabled, "ai home switch");
        Ok(AiHome {
            hub_id: home.hub_id,
            enabled: home.enabled,
            utc_offset_minutes: home.utc_offset_minutes,
        })
    }

    /// `GET /v1/ai/captions`: captions since `since_ms` (at most 7 days).
    pub async fn captions(
        &self,
        account: &str,
        hub_id: &str,
        since_ms: Option<i64>,
    ) -> Result<CaptionList, ApiError> {
        self.require_owner(account, hub_id).await?;
        let now = self.clock.now_millis();
        let from = since_ms.unwrap_or(0).max(now - 7 * 86_400_000);
        let captions = self
            .store
            .events(hub_id, from, now + 300_000, 500)
            .await?
            .into_iter()
            .filter(|e| e.account == account)
            .filter_map(|e| {
                let caption = Caption {
                    text: e.caption?,
                    source: CaptionSource::Cloud,
                    tags: e.tags,
                };
                let at = Utc.timestamp_millis_opt(e.at_ms).single()?;
                // The moment's other events show the same line.
                let ids = std::iter::once(e.event_id).chain(e.also);
                Some(
                    ids.map(|event_id| EventCaption {
                        hub_id: e.hub_id.clone(),
                        event_id,
                        camera_id: e.camera_id.clone(),
                        at,
                        caption: caption.clone(),
                    })
                    .collect::<Vec<_>>(),
                )
            })
            .flatten()
            .collect();
        Ok(CaptionList { captions })
    }

    /// `GET /v1/ai/summary`: the home's summary for a local day (today
    /// when `day` is absent).
    pub async fn summary(
        &self,
        account: &str,
        hub_id: &str,
        day: Option<&str>,
    ) -> Result<Summary, ApiError> {
        self.require_owner(account, hub_id).await?;
        let minutes = self
            .store
            .home(hub_id)
            .await?
            .map(|h| h.utc_offset_minutes)
            .unwrap_or(0);
        let today = local_day(self.clock.now(), minutes).0;
        let day = match day {
            Some(d) if chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok() => d.to_string(),
            Some(_) => return Err(ApiError::bad_request("Invalid day")),
            None => today,
        };
        // Only the summary written for this account: a hub that changed
        // hands never shows its previous owner's (nor a row from before
        // summaries named their account).
        let mine = self
            .store
            .summary(hub_id, &day)
            .await?
            .filter(|s| s.account == account);
        if let Some(s) = mine {
            return Ok(Summary {
                hub_id: hub_id.to_string(),
                day,
                state: SummaryState::Ready,
                text: Some(s.text),
                events: s.events,
                updated_at: Utc.timestamp_millis_opt(s.updated_ms).single(),
            });
        }
        let pending = self.store.batches().await?.iter().any(|b| {
            b.items
                .iter()
                .any(|i| i.hub_id == hub_id && i.day == day && i.account == account)
        });
        Ok(Summary {
            hub_id: hub_id.to_string(),
            day,
            state: if pending {
                SummaryState::Pending
            } else {
                SummaryState::None
            },
            text: None,
            events: 0,
            updated_at: None,
        })
    }

    /// Counts a question against today's cap, or says when it resets.
    pub async fn take_question(&self, account: &str, limits: &AiLimits) -> Result<u32, ApiError> {
        let now = self.clock.now();
        let day = utc_day(now);
        // One conditional add: parallel questions never pass the cap.
        let u = self
            .store
            .reserve(account, &day, Counted::Question, limits)
            .await?
            .ok_or_else(|| ApiError::rate_limited(to_midnight(now)))?;
        Ok(limits.questions.saturating_sub(u.questions))
    }

    pub(crate) fn anthropic(&self) -> Result<&Arc<dyn Anthropic>, ApiError> {
        self.api()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_days_follow_the_offset() {
        let t = Utc.with_ymd_and_hms(2026, 12, 4, 23, 30, 0).unwrap();
        assert_eq!(local_day(t, 0).0, "2026-12-04");
        assert_eq!(local_day(t, 60).0, "2026-12-05");
        assert_eq!(local_day(t, -300).0, "2026-12-04");
        let (_, start, end) = local_day(t, 60);
        assert_eq!(end - start, 86_400_000);
        assert_eq!(local_time(t.timestamp_millis(), 60), "2026-12-05 00:30");
        assert_eq!(to_midnight(t), 1800);
    }
}
