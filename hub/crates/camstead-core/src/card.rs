//! The camera's own card (`contracts/hub-api.md`, "The camera's card"):
//! whether one is in and ready, its space, whether the camera overwrites
//! its oldest recordings when it's full, which streams it records, and a
//! format, which erases every recording on it.
//!
//! The format is the owner's, behind the app's two confirmations, and
//! names the revision the owner saw: a card that changed in between (taken
//! out, swapped, filled) isn't formatted.

use serde::{Deserialize, Serialize};

use crate::api::StreamId;
use crate::detection::revision;
use crate::driver::DriverError;

/// What the camera says about its card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CardState {
    /// In, formatted and mounted: the camera records to it.
    Ready,
    /// In, but not formatted (a new card, or one from another device): it
    /// records nothing until it's formatted.
    Unformatted,
    /// In and formatted, but the camera can't use it (a card error).
    Unmounted,
    /// No card.
    None,
}

/// `GET /v1/cameras/{id}/card`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraCard {
    pub revision: String,
    pub state: CardState,
    /// The card's size and what's left on it, in MiB; absent without a card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity_mib: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_mib: Option<u64>,
    /// When the card is full the camera deletes its oldest recordings
    /// (true) or stops recording (false). Absent when it has no such
    /// setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overwrite: Option<bool>,
    /// The streams the camera records to the card. Reolink records both,
    /// with no setting to choose.
    pub streams: Vec<StreamId>,
}

/// `PUT /v1/cameras/{id}/card`: what's left out stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CardPatch {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overwrite: Option<bool>,
}

/// `POST /v1/cameras/{id}/card/format`: the card the owner saw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormatRequest {
    pub revision: String,
}

impl CameraCard {
    /// The revision names the card and its settings, not its free space,
    /// which changes with every recording the camera writes.
    pub fn sealed(mut self) -> Self {
        let free = self.free_mib.take();
        self.revision = String::new();
        self.revision = revision(&self);
        self.free_mib = free;
        self
    }

    pub fn check(&self, patch: &CardPatch) -> Result<(), DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        if patch.overwrite.is_some() && self.overwrite.is_none() {
            return Err(DriverError::Unsupported("overwriting when full".into()));
        }
        Ok(())
    }

    /// The card read back has what `patch` asked for.
    pub fn shows(&self, patch: &CardPatch) -> bool {
        patch.overwrite.is_none_or(|on| self.overwrite == Some(on))
    }

    /// A format of the card the owner saw: a card is in, and nothing
    /// changed since.
    pub fn check_format(&self, req: &FormatRequest) -> Result<(), DriverError> {
        if req.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        if self.state == CardState::None {
            return Err(DriverError::Unsupported("no card to format".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> CameraCard {
        CameraCard {
            revision: String::new(),
            state: CardState::Ready,
            capacity_mib: Some(488_095),
            free_mib: Some(304_570),
            overwrite: Some(true),
            streams: vec![StreamId::Main, StreamId::Sub],
        }
        .sealed()
    }

    #[test]
    fn a_format_needs_the_card_the_owner_saw() {
        let c = card();
        assert_eq!(
            c.check_format(&FormatRequest {
                revision: c.revision.clone()
            }),
            Ok(())
        );
        assert_eq!(
            c.check_format(&FormatRequest { revision: "stale".into() }),
            Err(DriverError::SettingChanged)
        );
        // The camera recording meanwhile is still the same card…
        let fuller = CameraCard {
            free_mib: Some(300_000),
            ..c.clone()
        }
        .sealed();
        assert_eq!(
            fuller.check_format(&FormatRequest {
                revision: c.revision.clone()
            }),
            Ok(())
        );
        // …another size is another card.
        let other = CameraCard {
            capacity_mib: Some(30_436),
            ..c.clone()
        }
        .sealed();
        assert_eq!(
            other.check_format(&FormatRequest {
                revision: c.revision.clone()
            }),
            Err(DriverError::SettingChanged)
        );
        let none = CameraCard {
            state: CardState::None,
            capacity_mib: None,
            free_mib: None,
            ..c
        }
        .sealed();
        assert!(matches!(
            none.check_format(&FormatRequest {
                revision: none.revision.clone()
            }),
            Err(DriverError::Unsupported(_))
        ));
    }

    #[test]
    fn overwrite_is_checked_against_what_the_camera_has() {
        let c = card();
        let patch = CardPatch {
            revision: c.revision.clone(),
            overwrite: Some(false),
        };
        assert_eq!(c.check(&patch), Ok(()));
        assert!(!c.shows(&patch));
        let without = CameraCard { overwrite: None, ..c }.sealed();
        let patch = CardPatch {
            revision: without.revision.clone(),
            overwrite: Some(false),
        };
        assert!(matches!(without.check(&patch), Err(DriverError::Unsupported(_))));
    }
}
