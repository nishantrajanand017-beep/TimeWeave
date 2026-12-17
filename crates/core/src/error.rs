//! Common error type.
//!
//! Errors crossing the IPC boundary are reduced to an [`ErrorCode`] plus a
//! human-readable message. Codes are stable identifiers the frontend can
//! branch on; messages are for display only and must never contain captured
//! activity data.

use serde::{Deserialize, Serialize};

/// Stable, machine-readable error categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Caller supplied input that failed validation.
    InvalidInput,
    /// The requested capability exists in the architecture but is not built yet.
    NotImplemented,
    /// The current platform does not support the requested capability.
    UnsupportedPlatform,
    /// The action is blocked by the user's privacy settings or product rules.
    PrivacyBlocked,
    /// A storage-layer failure.
    Storage,
    /// The local AI runtime is unavailable or returned an error.
    AiUnavailable,
    /// An unexpected internal failure.
    Internal,
}

/// The error type shared by all internal crates.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CoreError {
    #[error("invalid input for `{field}`: {reason}")]
    InvalidInput { field: &'static str, reason: String },

    #[error("{feature} is not implemented yet")]
    NotImplemented { feature: &'static str },

    #[error("{feature} is not supported on {platform}")]
    UnsupportedPlatform {
        feature: &'static str,
        platform: &'static str,
    },

    #[error("blocked by privacy policy: {reason}")]
    PrivacyBlocked { reason: String },

    #[error("storage error: {0}")]
    Storage(String),

    #[error("local AI unavailable: {0}")]
    AiUnavailable(String),

    #[error("internal error: {0}")]
    Internal(String),
}

impl CoreError {
    /// Convenience constructor for validation failures.
    pub fn invalid(field: &'static str, reason: impl Into<String>) -> Self {
        Self::InvalidInput {
            field,
            reason: reason.into(),
        }
    }

    /// The stable code for this error.
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::InvalidInput { .. } => ErrorCode::InvalidInput,
            Self::NotImplemented { .. } => ErrorCode::NotImplemented,
            Self::UnsupportedPlatform { .. } => ErrorCode::UnsupportedPlatform,
            Self::PrivacyBlocked { .. } => ErrorCode::PrivacyBlocked,
            Self::Storage(_) => ErrorCode::Storage,
            Self::AiUnavailable(_) => ErrorCode::AiUnavailable,
            Self::Internal(_) => ErrorCode::Internal,
        }
    }
}

/// Result alias used across internal crates.
pub type CoreResult<T> = Result<T, CoreError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_serialize_as_snake_case() {
        let json = serde_json::to_string(&ErrorCode::NotImplemented).unwrap();
        assert_eq!(json, "\"not_implemented\"");
    }

    #[test]
    fn error_maps_to_code() {
        let err = CoreError::invalid("limit", "must be positive");
        assert_eq!(err.code(), ErrorCode::InvalidInput);
        assert_eq!(
            err.to_string(),
            "invalid input for `limit`: must be positive"
        );
    }
}
