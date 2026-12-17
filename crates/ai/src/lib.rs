//! Local AI integration.
//!
//! All model inference runs through a locally hosted Ollama server. The
//! endpoint is validated to be a loopback address so that activity data can
//! never be sent off the machine, even by misconfiguration.
//!
//! - [`http`]: a minimal HTTP client that only connects to loopback IPs.
//! - [`ollama`]: the Ollama API (status, models, embeddings, chat).
//! - [`vector`]: embedding storage format and similarity.
//! - [`prompt`]: grounded prompts and citation checking.

pub mod http;
pub mod ollama;
pub mod prompt;
pub mod vector;

pub use ollama::{ChatMessage, Endpoint, ModelBackend, ModelInfo, OllamaClient};

use dtm_core::error::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};

/// Default Ollama endpoint.
pub const DEFAULT_ENDPOINT: &str = "http://127.0.0.1:11434";

/// Local AI configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiConfig {
    pub endpoint: String,
    /// Model used for embeddings (semantic search).
    pub embedding_model: String,
    /// Model used for summaries and natural-language answers.
    pub language_model: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_ENDPOINT.into(),
            embedding_model: "nomic-embed-text".into(),
            language_model: "llama3.2:3b".into(),
        }
    }
}

/// Accept only `http://` endpoints on a loopback host.
pub fn validate_endpoint(endpoint: &str) -> CoreResult<()> {
    let rest = endpoint
        .strip_prefix("http://")
        .ok_or_else(|| CoreError::invalid("endpoint", "must start with http:// (local only)"))?;
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return Err(CoreError::invalid(
            "endpoint",
            "must not contain credentials",
        ));
    }
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    let is_loopback = host.eq_ignore_ascii_case("localhost")
        || host == "::1"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback());
    if is_loopback {
        Ok(())
    } else {
        Err(CoreError::PrivacyBlocked {
            reason: "the AI endpoint must be on this computer".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_endpoints_are_accepted() {
        for ok in [
            DEFAULT_ENDPOINT,
            "http://localhost:11434",
            "http://127.0.0.5:8080/api",
            "http://[::1]:11434",
        ] {
            assert!(validate_endpoint(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn remote_endpoints_are_rejected() {
        for bad in [
            "https://api.example.com",
            "http://192.168.1.10:11434",
            "http://example.com",
            "http://127.0.0.1.example.com",
            "http://user@127.0.0.1:11434",
            "ftp://127.0.0.1",
        ] {
            assert!(validate_endpoint(bad).is_err(), "{bad}");
        }
    }
}
