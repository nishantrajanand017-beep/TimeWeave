//! Subsystem status reporting for the UI shell.

use serde::{Deserialize, Serialize};

/// Lifecycle of a subsystem as presented to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    /// Working and enabled.
    Ready,
    /// Implemented but switched off by the user.
    Disabled,
    /// Part of the architecture, not yet built.
    NotImplemented,
    /// Not supported on this operating system.
    Unsupported,
}

/// Status of one subsystem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubsystemStatus {
    /// Stable identifier, e.g. `"capture"`.
    pub id: &'static str,
    /// Display label.
    pub label: &'static str,
    pub availability: Availability,
    /// Short explanation shown next to the status.
    pub detail: String,
}

impl SubsystemStatus {
    pub fn not_implemented(id: &'static str, label: &'static str, phase: &str) -> Self {
        Self {
            id,
            label,
            availability: Availability::NotImplemented,
            detail: format!("Planned for {phase}"),
        }
    }
}
