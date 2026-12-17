//! Hosted billing and automatic context access.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Plan {
    #[default]
    Free,
    Pro,
    Ultra,
}

impl Plan {
    pub fn databases(self) -> Option<i64> {
        match self {
            Self::Free => Some(1),
            Self::Pro => Some(5),
            Self::Ultra => None,
        }
    }
    pub fn max_bytes(self) -> Option<u64> {
        match self {
            Self::Free => Some(30 << 20),
            Self::Pro => Some(1 << 30),
            Self::Ultra => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Pro => "pro",
            Self::Ultra => "ultra",
        }
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub struct ContextAccess {
    pub context: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Summary {
    pub enabled: bool,
    pub admin: bool,
    pub manages: bool,
    pub plan: Plan,
    pub paid: Plan,
    pub complimentary: Plan,
    pub active: Option<i64>,
    pub max_databases: Option<i64>,
    pub max_bytes: Option<u64>,
    pub context: bool,
    pub status: Option<String>,
    pub customer: bool,
    pub checkout: bool,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanRequest {
    pub plan: Plan,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Discount {
    pub code: String,
    pub percent: Option<u32>,
    pub cents: Option<u32>,
    pub duration: String,
    pub plan: Option<Plan>,
    pub expires_at: Option<i64>,
    pub max_redemptions: Option<u32>,
}
