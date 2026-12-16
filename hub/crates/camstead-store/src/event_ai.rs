//! What the hub's local AI found in each event's picture (ADR 0113): its
//! labels and boxes, a caption, and the picture's embedding for search.
//! One row an event, removed with it.

use std::collections::HashMap;

use camstead_core::api::EventAi;
use camstead_core::hub_zones::Position;
use rusqlite::{OptionalExtension, params};

use super::{EventRecord, Result, Store, build_event, camera_in, event_row};

/// Rows whose event is gone.
pub(crate) const ORPHANS: &str = "DELETE FROM event_ai WHERE event_id NOT IN (SELECT id FROM events)";

const EVENT_COLUMNS: &str =
    "e.id, e.camera_id, e.kind, e.started_at, e.ended_at, e.has_snapshot, (SELECT c.id FROM clips c WHERE c.id = e.clip_id)";

/// An event with its picture's embedding, for a search.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchRow {
    pub event: EventRecord,
    pub embedding: Vec<u8>,
}

impl Store {
    fn ensure_ai_row(c: &rusqlite::Connection, event_id: &str) -> Result<()> {
        c.execute("INSERT OR IGNORE INTO event_ai(event_id) VALUES (?1)", [event_id])?;
        Ok(())
    }

    /// The hub, not the camera, raised this event.
    pub fn set_event_by_hub(&self, event_id: &str) -> Result<()> {
        self.with(|c| {
            Self::ensure_ai_row(c, event_id)?;
            c.execute("UPDATE event_ai SET by_hub = 1 WHERE event_id = ?1", [event_id])?;
            Ok(())
        })
    }

    /// What detection found in the event's picture (replaces what was there).
    pub fn set_event_found(&self, event_id: &str, labels: &[String], boxes: &[Position]) -> Result<()> {
        let labels = serde_json::to_string(labels).unwrap_or_else(|_| "[]".into());
        let boxes = serde_json::to_string(boxes).unwrap_or_else(|_| "[]".into());
        self.with(|c| {
            Self::ensure_ai_row(c, event_id)?;
            c.execute(
                "UPDATE event_ai SET labels = ?2, boxes = ?3 WHERE event_id = ?1",
                params![event_id, labels, boxes],
            )?;
            Ok(())
        })
    }

    pub fn set_event_caption(&self, event_id: &str, caption: &str) -> Result<()> {
        self.with(|c| {
            Self::ensure_ai_row(c, event_id)?;
            c.execute("UPDATE event_ai SET caption = ?2 WHERE event_id = ?1", params![event_id, caption])?;
            Ok(())
        })
    }

    /// The picture's embedding by the search model `model`.
    pub fn set_event_embedding(&self, event_id: &str, model: &str, embedding: &[u8]) -> Result<()> {
        self.with(|c| {
            Self::ensure_ai_row(c, event_id)?;
            c.execute(
                "UPDATE event_ai SET model = ?2, embedding = ?3 WHERE event_id = ?1",
                params![event_id, model, embedding],
            )?;
            Ok(())
        })
    }

    /// What the AI found for each of `ids` that it looked at.
    pub fn event_ai(&self, ids: &[String]) -> Result<HashMap<String, EventAi>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        self.with(|c| {
            let mut out = HashMap::new();
            let mut stmt = c.prepare("SELECT by_hub, labels, boxes, caption FROM event_ai WHERE event_id = ?1")?;
            for id in ids {
                let row = stmt
                    .query_row([id], |r| {
                        Ok((
                            r.get::<_, bool>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<String>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                        ))
                    })
                    .optional()?;
                if let Some((by_hub, labels, boxes, caption)) = row {
                    out.insert(
                        id.clone(),
                        EventAi {
                            by_hub,
                            labels: labels.and_then(|l| serde_json::from_str(&l).ok()).unwrap_or_default(),
                            boxes: boxes.and_then(|b| serde_json::from_str(&b).ok()).unwrap_or_default(),
                            caption,
                        },
                    );
                }
            }
            Ok(out)
        })
    }

    /// The newest `limit` events with an embedding by `model`, of the `only`
    /// cameras (None: every camera) and `camera_id` if given.
    pub fn event_embeddings(&self, only: Option<&[String]>, camera_id: Option<&str>, model: &str, limit: u32) -> Result<Vec<SearchRow>> {
        if only.is_some_and(<[String]>::is_empty) {
            return Ok(Vec::new());
        }
        self.with(|c| {
            let mut args = vec![model.to_string()];
            let mut sql = format!(
                "SELECT {EVENT_COLUMNS}, a.embedding FROM events e JOIN event_ai a ON a.event_id = e.id \
                 WHERE a.model = ?1 AND a.embedding IS NOT NULL"
            );
            push_scope(&mut sql, &mut args, only, camera_id);
            sql.push_str(&format!(" ORDER BY e.id DESC LIMIT {limit}"));
            let mut stmt = c.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| {
                Ok((event_row(r)?, r.get::<_, Vec<u8>>(7)?))
            })?;
            rows.map(|r| {
                let (row, embedding) = r?;
                Ok(SearchRow {
                    event: build_event(row)?,
                    embedding,
                })
            })
            .collect()
        })
    }

    /// Events whose labels or caption hold every word of `words`, newest
    /// first.
    pub fn events_by_words(
        &self,
        only: Option<&[String]>,
        camera_id: Option<&str>,
        words: &[String],
        limit: u32,
    ) -> Result<Vec<EventRecord>> {
        if only.is_some_and(<[String]>::is_empty) || words.is_empty() {
            return Ok(Vec::new());
        }
        self.with(|c| {
            let mut args: Vec<String> = Vec::new();
            let mut sql = format!("SELECT {EVENT_COLUMNS} FROM events e JOIN event_ai a ON a.event_id = e.id WHERE 1=1");
            for w in words {
                args.push(format!("%{}%", w.replace(['%', '_'], "")));
                let n = args.len();
                sql.push_str(&format!(
                    " AND (lower(coalesce(a.labels, '')) LIKE ?{n} OR lower(coalesce(a.caption, '')) LIKE ?{n} OR e.kind LIKE ?{n})"
                ));
            }
            push_scope(&mut sql, &mut args, only, camera_id);
            sql.push_str(&format!(" ORDER BY e.id DESC LIMIT {}", limit.clamp(1, 200)));
            let mut stmt = c.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), event_row)?;
            rows.map(|r| build_event(r?)).collect()
        })
    }
}

fn push_scope(sql: &mut String, args: &mut Vec<String>, only: Option<&[String]>, camera_id: Option<&str>) {
    if let Some(only) = only {
        sql.push_str(&camera_in(only, args).replace("camera_id", "e.camera_id"));
    }
    if let Some(cam) = camera_id {
        args.push(cam.to_string());
        sql.push_str(&format!(" AND e.camera_id = ?{}", args.len()));
    }
}

#[cfg(test)]
mod tests {
    use camstead_core::api::Detection;
    use chrono::{TimeZone, Utc};

    use super::*;

    fn event(id: &str, cam: &str) -> EventRecord {
        EventRecord {
            id: id.into(),
            camera_id: cam.into(),
            kind: Detection::Motion,
            started_at: Utc.with_ymd_and_hms(2026, 12, 4, 10, 0, 0).unwrap(),
            ended_at: None,
            has_snapshot: true,
            clip_id: None,
        }
    }

    #[test]
    fn an_event_keeps_what_the_ai_found_and_loses_it_with_the_event() {
        let s = Store::open_in_memory().unwrap();
        s.insert_event(&event("e1", "c1")).unwrap();
        s.insert_event(&event("e2", "c2")).unwrap();
        let dog = Position::from_fractions(Detection::Pet, 0.1, 0.2, 0.3, 0.9).unwrap();
        s.set_event_found("e1", &["dog".into(), "person".into()], &[dog]).unwrap();
        s.set_event_caption("e1", "a man walking a dog on a beach").unwrap();
        s.set_event_embedding("e1", "clip", &[1, 2, 3, 4]).unwrap();
        s.set_event_by_hub("e2").unwrap();

        let ai = s.event_ai(&["e1".into(), "e2".into(), "nope".into()]).unwrap();
        assert_eq!(ai["e1"].labels, vec!["dog", "person"]);
        assert_eq!(ai["e1"].boxes, vec![dog]);
        assert_eq!(ai["e1"].caption.as_deref(), Some("a man walking a dog on a beach"));
        assert!(!ai["e1"].by_hub && ai["e2"].by_hub);
        assert!(!ai.contains_key("nope"));

        // Words: labels, captions; scoped by camera.
        let ids = |v: Vec<EventRecord>| v.into_iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(s.events_by_words(None, None, &["dog".into()], 10).unwrap()), vec!["e1"]);
        assert_eq!(
            ids(s.events_by_words(None, None, &["beach".into(), "man".into()], 10).unwrap()),
            vec!["e1"]
        );
        assert!(
            s.events_by_words(Some(&["c2".into()]), None, &["dog".into()], 10)
                .unwrap()
                .is_empty()
        );
        assert!(s.events_by_words(None, None, &["cat".into()], 10).unwrap().is_empty());

        let rows = s.event_embeddings(None, None, "clip", 100).unwrap();
        assert_eq!(
            (rows.len(), rows[0].event.id.as_str(), rows[0].embedding.as_slice()),
            (1, "e1", &[1u8, 2, 3, 4][..])
        );
        assert!(s.event_embeddings(None, None, "other", 100).unwrap().is_empty());
        assert!(s.event_embeddings(None, Some("c2"), "clip", 100).unwrap().is_empty());

        s.delete_event("e1").unwrap();
        assert!(!s.event_ai(&["e1".into()]).unwrap().contains_key("e1"));
        s.delete_camera("c2").unwrap();
        assert!(s.event_ai(&["e2".into()]).unwrap().is_empty());
    }
}
