//! The two Workshop result types the helper prints, copied from skwd-deck's wall-proto crate
//! (crates/wall-proto/src/sources.rs) so the fork builds on its own.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkshopDetails {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub creator_id: String,
    #[serde(default)]
    pub creator_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscriptions: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub votes_up: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub votes_down: Option<u32>,
    #[serde(default)]
    pub time_created: u64,
    #[serde(default)]
    pub time_updated: u64,
    #[serde(default)]
    pub previews: Vec<WorkshopPreview>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkshopPreview {
    Image { url: String },
    Youtube { id: String },
}
