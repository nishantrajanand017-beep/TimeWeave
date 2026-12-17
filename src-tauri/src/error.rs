//! IPC error type.
//!
//! Every command returns `Result<T, CommandError>`. On the frontend this
//! arrives as `{ code, message }` (see `src/contracts/commands.ts`).

use dtm_core::error::{CoreError, ErrorCode};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandError {
    pub code: ErrorCode,
    pub message: String,
}

impl From<CoreError> for CommandError {
    fn from(err: CoreError) -> Self {
        Self {
            code: err.code(),
            message: err.to_string(),
        }
    }
}

pub type CommandResult<T> = Result<T, CommandError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_to_code_and_message() {
        let err = CommandError::from(CoreError::NotImplemented { feature: "x" });
        let json = serde_json::to_value(&err).unwrap();
        assert_eq!(json["code"], "not_implemented");
        assert_eq!(json["message"], "x is not implemented yet");
    }
}
