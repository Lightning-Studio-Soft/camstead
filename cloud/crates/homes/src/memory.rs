//! [`HomeStore`] in memory: tests, and the local server's unit tests.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;
use camstead_platform::error::ApiError;

use crate::store::{
    BackupRecord, Claim, HistoryPurge, HistoryRecord, HomeStore, JoinRecord, Link, Member,
    SettingsRecord,
};

#[derive(Default)]
struct Inner {
    links: HashMap<String, Link>,
    /// (hub, account) → the member.
    members: HashMap<(String, String), Member>,
    spent: HashMap<String, i64>,
    claims: HashMap<String, Claim>,
    joins: HashMap<String, JoinRecord>,
    backups: HashMap<String, BackupRecord>,
    settings: HashMap<String, SettingsRecord>,
    /// stream → its hub, and until when.
    streams: HashMap<String, (String, i64)>,
    purges: HashMap<String, HistoryPurge>,
    /// stream → entries.
    history: HashMap<String, Vec<HistoryRecord>>,
}

#[derive(Default)]
pub struct MemoryHomes(Mutex<Inner>);

impl MemoryHomes {
    pub fn new() -> Self {
        Self::default()
    }

    fn inner(&self) -> Result<MutexGuard<'_, Inner>, ApiError> {
        self.0.lock().map_err(|_| ApiError::internal("homes lock"))
    }
}

fn without_sealed(b: &BackupRecord) -> BackupRecord {
    BackupRecord {
        sealed: String::new(),
        ..b.clone()
    }
}

#[async_trait]
impl HomeStore for MemoryHomes {
    async fn put_link(&self, link: &Link) -> Result<(), ApiError> {
        self.inner()?
            .links
            .insert(link.hub_id.clone(), link.clone());
        Ok(())
    }

    async fn link(&self, hub_id: &str) -> Result<Option<Link>, ApiError> {
        Ok(self.inner()?.links.get(hub_id).cloned())
    }

    async fn links_of(&self, account_id: &str) -> Result<Vec<Link>, ApiError> {
        Ok(self
            .inner()?
            .links
            .values()
            .filter(|l| l.account_id == account_id)
            .cloned()
            .collect())
    }

    async fn delete_link(&self, hub_id: &str) -> Result<Option<Link>, ApiError> {
        Ok(self.inner()?.links.remove(hub_id))
    }

    async fn put_member(&self, member: &Member) -> Result<(), ApiError> {
        self.inner()?.members.insert(
            (member.hub_id.clone(), member.account_id.clone()),
            member.clone(),
        );
        Ok(())
    }

    async fn member(&self, hub_id: &str, account_id: &str) -> Result<Option<Member>, ApiError> {
        let key = (hub_id.to_string(), account_id.to_string());
        Ok(self.inner()?.members.get(&key).cloned())
    }

    async fn members_of(&self, hub_id: &str) -> Result<Vec<Member>, ApiError> {
        let inner = self.inner()?;
        let of = inner.members.values().filter(|m| m.hub_id == hub_id);
        Ok(of.cloned().collect())
    }

    async fn memberships_of(&self, account_id: &str) -> Result<Vec<Member>, ApiError> {
        let inner = self.inner()?;
        let of = inner
            .members
            .values()
            .filter(|m| m.account_id == account_id);
        Ok(of.cloned().collect())
    }

    async fn delete_member(&self, hub_id: &str, account_id: &str) -> Result<(), ApiError> {
        let key = (hub_id.to_string(), account_id.to_string());
        self.inner()?.members.remove(&key);
        Ok(())
    }

    async fn spend(&self, jti: &str, expires_at: i64, now: i64) -> Result<bool, ApiError> {
        let mut inner = self.inner()?;
        inner.spent.retain(|_, exp| *exp > now);
        if inner.spent.contains_key(jti) {
            return Ok(false);
        }
        inner.spent.insert(jti.to_string(), expires_at);
        Ok(true)
    }

    async fn claim(&self, camera: &str) -> Result<Option<Claim>, ApiError> {
        Ok(self.inner()?.claims.get(camera).cloned())
    }

    async fn swap_claim(&self, claim: &Claim, expected: Option<&str>) -> Result<bool, ApiError> {
        let mut inner = self.inner()?;
        let holder = inner
            .claims
            .get(&claim.camera)
            .map(|c| c.account_id.as_str());
        if holder != expected {
            return Ok(false);
        }
        inner.claims.insert(claim.camera.clone(), claim.clone());
        Ok(true)
    }

    async fn release_claim(&self, camera: &str, account_id: &str) -> Result<bool, ApiError> {
        let mut inner = self.inner()?;
        if inner
            .claims
            .get(camera)
            .is_some_and(|c| c.account_id == account_id)
        {
            inner.claims.remove(camera);
            return Ok(true);
        }
        Ok(false)
    }

    async fn claims_of(&self, account_id: &str) -> Result<Vec<Claim>, ApiError> {
        Ok(self
            .inner()?
            .claims
            .values()
            .filter(|c| c.account_id == account_id)
            .cloned()
            .collect())
    }

    async fn put_join(&self, join: &JoinRecord) -> Result<(), ApiError> {
        self.inner()?.joins.insert(join.id.clone(), join.clone());
        Ok(())
    }

    async fn join(&self, id: &str) -> Result<Option<JoinRecord>, ApiError> {
        Ok(self.inner()?.joins.get(id).cloned())
    }

    async fn joins_of(&self, account_id: &str) -> Result<Vec<JoinRecord>, ApiError> {
        Ok(self
            .inner()?
            .joins
            .values()
            .filter(|j| j.owner_account == account_id || j.asker_account == account_id)
            .cloned()
            .collect())
    }

    async fn delete_join(&self, id: &str) -> Result<(), ApiError> {
        self.inner()?.joins.remove(id);
        Ok(())
    }

    async fn put_backup(&self, backup: &BackupRecord) -> Result<(), ApiError> {
        self.inner()?
            .backups
            .insert(backup.hub_id.clone(), backup.clone());
        Ok(())
    }

    async fn backup(&self, hub_id: &str) -> Result<Option<BackupRecord>, ApiError> {
        Ok(self.inner()?.backups.get(hub_id).cloned())
    }

    async fn backups_of(&self, account_id: &str) -> Result<Vec<BackupRecord>, ApiError> {
        Ok(self
            .inner()?
            .backups
            .values()
            .filter(|b| b.account_id == account_id)
            .map(without_sealed)
            .collect())
    }

    async fn backups_page(
        &self,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BackupRecord>, ApiError> {
        let mut all: Vec<BackupRecord> = self
            .inner()?
            .backups
            .values()
            .filter(|b| after.is_none_or(|a| b.hub_id.as_str() > a))
            .map(without_sealed)
            .collect();
        all.sort_by(|a, b| a.hub_id.cmp(&b.hub_id));
        all.truncate(limit);
        Ok(all)
    }

    async fn update_backup(
        &self,
        seen: &BackupRecord,
        next: &BackupRecord,
    ) -> Result<bool, ApiError> {
        let mut inner = self.inner()?;
        let Some(b) = inner
            .backups
            .get_mut(&seen.hub_id)
            .filter(|b| b.stamp() == seen.stamp())
        else {
            return Ok(false);
        };
        b.paid_seen_at = next.paid_seen_at;
        b.paid_until = next.paid_until;
        b.unlinked_at = next.unlinked_at;
        Ok(true)
    }

    async fn expire_backup(&self, seen: &BackupRecord) -> Result<bool, ApiError> {
        let mut inner = self.inner()?;
        let same = inner
            .backups
            .get(&seen.hub_id)
            .is_some_and(|b| b.stamp() == seen.stamp());
        if same {
            inner.backups.remove(&seen.hub_id);
        }
        Ok(same)
    }

    async fn delete_backup(&self, hub_id: &str) -> Result<(), ApiError> {
        self.inner()?.backups.remove(hub_id);
        Ok(())
    }

    async fn settings(&self, account_id: &str) -> Result<Option<SettingsRecord>, ApiError> {
        Ok(self.inner()?.settings.get(account_id).cloned())
    }

    async fn put_settings(&self, rec: &SettingsRecord, expected: u64) -> Result<bool, ApiError> {
        let mut inner = self.inner()?;
        let current = inner
            .settings
            .get(&rec.account_id)
            .map_or(0, |s| s.revision);
        if current != expected {
            return Ok(false);
        }
        inner.settings.insert(rec.account_id.clone(), rec.clone());
        Ok(true)
    }

    async fn delete_settings(&self, account_id: &str) -> Result<(), ApiError> {
        self.inner()?.settings.remove(account_id);
        Ok(())
    }

    async fn bind_stream(
        &self,
        stream: &str,
        hub_id: &str,
        expires_at: i64,
    ) -> Result<bool, ApiError> {
        let mut inner = self.inner()?;
        let bound = inner
            .streams
            .entry(stream.to_string())
            .or_insert_with(|| (hub_id.to_string(), expires_at));
        if bound.0 != hub_id {
            return Ok(false);
        }
        bound.1 = expires_at;
        Ok(true)
    }

    async fn streams_of(&self, hub_id: &str) -> Result<Vec<String>, ApiError> {
        Ok(self
            .inner()?
            .streams
            .iter()
            .filter(|(_, (hub, _))| hub == hub_id)
            .map(|(stream, _)| stream.clone())
            .collect())
    }

    async fn queue_history_purge(&self, purge: &HistoryPurge) -> Result<(), ApiError> {
        self.inner()?
            .purges
            .insert(purge.stream.clone(), purge.clone());
        Ok(())
    }

    async fn history_purges(&self) -> Result<Vec<HistoryPurge>, ApiError> {
        Ok(self.inner()?.purges.values().cloned().collect())
    }

    async fn purge_history(&self, purge: &HistoryPurge) -> Result<u64, ApiError> {
        let mut inner = self.inner()?;
        let list = inner.history.entry(purge.stream.clone()).or_default();
        let before = list.len();
        list.retain(|e| e.at >= purge.before);
        let (gone, empty) = (before - list.len(), list.is_empty());
        if empty {
            inner.history.remove(&purge.stream);
            inner.streams.remove(&purge.stream);
        }
        inner.purges.remove(&purge.stream);
        Ok(gone as u64)
    }

    async fn put_history(&self, stream: &str, entries: &[HistoryRecord]) -> Result<(), ApiError> {
        let mut inner = self.inner()?;
        let list = inner.history.entry(stream.to_string()).or_default();
        for e in entries {
            list.retain(|x| !(x.id == e.id && x.at == e.at));
            list.push(e.clone());
        }
        Ok(())
    }

    async fn history(
        &self,
        stream: &str,
        before_ms: Option<i64>,
        limit: usize,
        now: i64,
    ) -> Result<Vec<HistoryRecord>, ApiError> {
        let mut inner = self.inner()?;
        let Some(list) = inner.history.get_mut(stream) else {
            return Ok(Vec::new());
        };
        list.retain(|e| e.expires_at > now);
        let mut out: Vec<HistoryRecord> = list
            .iter()
            .filter(|e| before_ms.is_none_or(|b| e.at.timestamp_millis() < b))
            .cloned()
            .collect();
        out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.id.cmp(&a.id)));
        out.truncate(limit);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_store_passes_the_scenarios() {
        crate::testing::store_scenarios(&MemoryHomes::new()).await;
    }
}
