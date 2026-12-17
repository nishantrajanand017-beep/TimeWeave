//! Ollama API client (local only).
//!
//! Endpoints accepted by [`Endpoint::parse`] are `http://` URLs whose host is
//! `localhost` or a loopback IP. `localhost` is mapped to `127.0.0.1` and
//! `::1` directly — no DNS lookup — so a hosts-file entry or resolver cannot
//! redirect requests elsewhere.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use dtm_core::error::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::http;
use crate::validate_endpoint;

const CONNECT_TIMEOUT: Duration = Duration::from_millis(1_500);
const STATUS_TIMEOUT: Duration = Duration::from_secs(5);
const EMBED_TIMEOUT: Duration = Duration::from_secs(180);
const CHAT_TIMEOUT: Duration = Duration::from_secs(300);
/// Context window requested for answers and summaries (tokens).
pub const CONTEXT_TOKENS: u32 = 8_192;

/// A validated local endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    url: String,
    host_header: String,
    addrs: Vec<SocketAddr>,
}

impl Endpoint {
    pub fn parse(url: &str) -> CoreResult<Self> {
        validate_endpoint(url)?;
        let rest = url.trim_end_matches('/').trim_start_matches("http://");
        if rest.contains('/') || rest.contains('?') || rest.contains('#') {
            return Err(CoreError::invalid(
                "endpoint",
                "give only the address and port, e.g. http://127.0.0.1:11434",
            ));
        }
        let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
            let (h, after) = v6
                .split_once(']')
                .ok_or_else(|| CoreError::invalid("endpoint", "unterminated IPv6 address"))?;
            (h, after.strip_prefix(':'))
        } else {
            match rest.split_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (rest, None),
            }
        };
        let port: u16 = match port {
            Some(p) => p
                .parse()
                .map_err(|_| CoreError::invalid("endpoint", "invalid port"))?,
            None => 80,
        };
        let ips: Vec<IpAddr> = if host.eq_ignore_ascii_case("localhost") {
            vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()]
        } else {
            let ip: IpAddr = host
                .parse()
                .map_err(|_| CoreError::invalid("endpoint", "invalid address"))?;
            vec![ip]
        };
        if ips.iter().any(|ip| !ip.is_loopback()) {
            return Err(CoreError::PrivacyBlocked {
                reason: "the AI endpoint must be on this computer".into(),
            });
        }
        Ok(Self {
            url: format!("http://{rest}"),
            host_header: rest.to_owned(),
            addrs: ips
                .into_iter()
                .map(|ip| SocketAddr::new(ip, port))
                .collect(),
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }
}

/// An installed model, as reported by Ollama.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub name: String,
    pub size_bytes: u64,
    pub family: Option<String>,
    pub parameter_size: Option<String>,
    /// Best guess from the model family/name: an embedding-only model.
    pub embedding: bool,
}

/// One chat message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// `system`, `user` or `assistant`.
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn new(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.to_owned(),
            content: content.into(),
        }
    }
}

/// What the app needs from a local model server. Implemented by
/// [`OllamaClient`]; tests substitute a fake.
pub trait ModelBackend: Send + Sync + std::fmt::Debug {
    /// Server version; fails when the server is not running.
    fn version(&self) -> CoreResult<String>;
    fn models(&self) -> CoreResult<Vec<ModelInfo>>;
    /// One vector per input, in order.
    fn embed(&self, model: &str, inputs: &[String]) -> CoreResult<Vec<Vec<f32>>>;
    /// The assistant's reply (non-streaming, low temperature). With
    /// `format` (a JSON schema) the reply is JSON of that shape.
    fn chat(
        &self,
        model: &str,
        messages: &[ChatMessage],
        format: Option<&serde_json::Value>,
    ) -> CoreResult<String>;
}

/// Client for an Ollama server on this computer.
#[derive(Debug, Clone)]
pub struct OllamaClient {
    endpoint: Endpoint,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: String,
}

#[derive(Deserialize)]
struct VersionBody {
    version: String,
}

#[derive(Deserialize)]
struct TagsBody {
    #[serde(default)]
    models: Vec<TagModel>,
}

#[derive(Deserialize)]
struct TagModel {
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    details: TagDetails,
}

#[derive(Deserialize, Default)]
struct TagDetails {
    family: Option<String>,
    #[serde(default)]
    families: Option<Vec<String>>,
    parameter_size: Option<String>,
}

#[derive(Deserialize)]
struct EmbedBody {
    embeddings: Vec<Vec<f32>>,
}

#[derive(Deserialize)]
struct ChatBody {
    message: ChatMessage,
}

/// Whether a model looks like an embedding model (family or name).
pub fn looks_like_embedding_model(name: &str, families: &[String]) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("embed")
        || n.contains("minilm")
        || n.starts_with("bge")
        || families
            .iter()
            .any(|f| f.to_ascii_lowercase().contains("bert"))
}

/// Same model name, ignoring an implicit `:latest` tag and case.
pub fn same_model(a: &str, b: &str) -> bool {
    fn norm(s: &str) -> String {
        let s = s.trim().to_ascii_lowercase();
        if s.contains(':') {
            s
        } else {
            format!("{s}:latest")
        }
    }
    norm(a) == norm(b)
}

impl OllamaClient {
    pub fn new(url: &str) -> CoreResult<Self> {
        Ok(Self {
            endpoint: Endpoint::parse(url)?,
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<&serde_json::Value>,
        timeout: Duration,
    ) -> CoreResult<Vec<u8>> {
        let bytes = body.map(serde_json::Value::to_string);
        let r = http::request(
            &self.endpoint.addrs,
            &self.endpoint.host_header,
            method,
            path,
            bytes.as_deref().map(str::as_bytes),
            CONNECT_TIMEOUT,
            timeout,
        )?;
        if r.status == 200 {
            return Ok(r.body);
        }
        let detail = serde_json::from_slice::<ErrorBody>(&r.body)
            .map_or_else(|_| format!("HTTP {}", r.status), |e| e.error);
        Err(CoreError::AiUnavailable(detail))
    }

    fn json<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> CoreResult<T> {
        serde_json::from_slice(bytes)
            .map_err(|e| CoreError::AiUnavailable(format!("unexpected answer from Ollama: {e}")))
    }
}

impl ModelBackend for OllamaClient {
    fn version(&self) -> CoreResult<String> {
        let b = self.call("GET", "/api/version", None, STATUS_TIMEOUT)?;
        Ok(Self::json::<VersionBody>(&b)?.version)
    }

    fn models(&self) -> CoreResult<Vec<ModelInfo>> {
        let b = self.call("GET", "/api/tags", None, STATUS_TIMEOUT)?;
        let mut models: Vec<ModelInfo> = Self::json::<TagsBody>(&b)?
            .models
            .into_iter()
            .map(|m| {
                let mut families = m.details.families.unwrap_or_default();
                families.extend(m.details.family.clone());
                ModelInfo {
                    embedding: looks_like_embedding_model(&m.name, &families),
                    name: m.name,
                    size_bytes: m.size,
                    family: m.details.family,
                    parameter_size: m.details.parameter_size,
                }
            })
            .collect();
        models.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(models)
    }

    fn embed(&self, model: &str, inputs: &[String]) -> CoreResult<Vec<Vec<f32>>> {
        if inputs.is_empty() {
            return Ok(Vec::new());
        }
        let b = self.call(
            "POST",
            "/api/embed",
            Some(&json!({ "model": model, "input": inputs, "truncate": true })),
            EMBED_TIMEOUT,
        )?;
        let out = Self::json::<EmbedBody>(&b)?.embeddings;
        if out.len() != inputs.len() || out.iter().any(Vec::is_empty) {
            return Err(CoreError::AiUnavailable(
                "Ollama returned the wrong number of embeddings".into(),
            ));
        }
        Ok(out)
    }

    fn chat(
        &self,
        model: &str,
        messages: &[ChatMessage],
        format: Option<&serde_json::Value>,
    ) -> CoreResult<String> {
        let mut body = json!({
            "model": model,
            "messages": messages,
            "stream": false,
            "options": { "temperature": 0.0, "seed": 7, "num_ctx": CONTEXT_TOKENS }
        });
        if let Some(f) = format {
            body["format"] = f.clone();
        }
        let b = self.call("POST", "/api/chat", Some(&body), CHAT_TIMEOUT)?;
        Ok(Self::json::<ChatBody>(&b)?.message.content)
    }
}

/// Where Ollama is installed, if it is (file checks only; nothing is run).
pub fn find_installation() -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        "ollama.exe"
    } else {
        "ollama"
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            candidates.push(
                PathBuf::from(local)
                    .join("Programs")
                    .join("Ollama")
                    .join(exe),
            );
        }
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            candidates.push(PathBuf::from(pf).join("Ollama").join(exe));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join(exe)));
    }
    candidates.into_iter().find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    #[test]
    fn endpoints_map_to_loopback_addresses_only() {
        let e = Endpoint::parse("http://localhost:11434").expect("ok");
        assert_eq!(e.addrs.len(), 2);
        assert!(
            e.addrs
                .iter()
                .all(|a| a.ip().is_loopback() && a.port() == 11434)
        );
        let e = Endpoint::parse("http://127.0.0.1:11434/").expect("ok");
        assert_eq!(e.url(), "http://127.0.0.1:11434");
        let e = Endpoint::parse("http://[::1]:9").expect("ok");
        assert_eq!(e.addrs, vec![SocketAddr::from((Ipv6Addr::LOCALHOST, 9))]);
        for bad in [
            "http://192.168.0.2:11434",
            "http://example.com:11434",
            "https://127.0.0.1",
            "http://127.0.0.1:11434/api",
            "http://127.0.0.1:notaport",
            "http://127.0.0.1:11434?x=1",
        ] {
            assert!(Endpoint::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn model_names_and_kinds() {
        assert!(same_model("llama3.2", "llama3.2:latest"));
        assert!(same_model("Nomic-Embed-Text", "nomic-embed-text:latest"));
        assert!(!same_model("llama3.2:3b", "llama3.2"));
        assert!(looks_like_embedding_model("nomic-embed-text:latest", &[]));
        assert!(looks_like_embedding_model("x", &["nomic-bert".into()]));
        assert!(!looks_like_embedding_model(
            "llama3.2:3b",
            &["llama".into()]
        ));
    }

    /// Serve `replies` (status, body) to consecutive requests; return the
    /// request bodies seen.
    fn fake_server(replies: Vec<(u16, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!("http://{}", listener.local_addr().expect("addr"));
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for (status, body) in replies {
                let (mut s, _) = listener.accept().expect("accept");
                let mut r = BufReader::new(s.try_clone().expect("clone"));
                let mut len = 0usize;
                let mut first = String::new();
                r.read_line(&mut first).expect("line");
                loop {
                    let mut line = String::new();
                    r.read_line(&mut line).expect("line");
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.strip_prefix("Content-Length: ") {
                        len = v.trim().parse().expect("len");
                    }
                }
                let mut b = vec![0; len];
                r.read_exact(&mut b).expect("body");
                seen.push(format!("{} {}", first.trim(), String::from_utf8_lossy(&b)));
                // Chunked, like Ollama for large bodies.
                write!(
                    s,
                    "HTTP/1.1 {status} X\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
                    body.len()
                )
                .expect("write");
            }
            seen
        });
        (url, handle)
    }

    #[test]
    fn client_speaks_the_ollama_api() {
        let (url, server) = fake_server(vec![
            (200, r#"{"version":"0.40.0"}"#.into()),
            (
                200,
                r#"{"models":[{"name":"llama3.2:3b","size":2000,"details":{"family":"llama","parameter_size":"3.2B"}},{"name":"nomic-embed-text:latest","size":274,"details":{"family":"nomic-bert","families":["nomic-bert"]}}]}"#.into(),
            ),
            (200, r#"{"embeddings":[[0.1,0.2],[0.3,0.4]]}"#.into()),
            (200, r#"{"message":{"role":"assistant","content":"Hi [R1]"},"done":true}"#.into()),
            (404, r#"{"error":"model \"nope\" not found"}"#.into()),
        ]);
        let c = OllamaClient::new(&url).expect("client");
        assert_eq!(c.version().expect("version"), "0.40.0");
        let models = c.models().expect("models");
        assert_eq!(models.len(), 2);
        assert!(!models[0].embedding && models[1].embedding);
        let v = c
            .embed("nomic-embed-text", &["a".into(), "b".into()])
            .expect("embed");
        assert_eq!(v, vec![vec![0.1, 0.2], vec![0.3, 0.4]]);
        let reply = c
            .chat(
                "llama3.2:3b",
                &[ChatMessage::new("user", "hello")],
                Some(&json!({"type": "object"})),
            )
            .expect("chat");
        assert_eq!(reply, "Hi [R1]");
        let err = c
            .chat("nope", &[ChatMessage::new("user", "x")], None)
            .expect_err("404");
        assert_eq!(
            err,
            CoreError::AiUnavailable("model \"nope\" not found".into())
        );
        let seen = server.join().expect("server");
        assert!(seen[0].starts_with("GET /api/version"));
        assert!(seen[2].starts_with("POST /api/embed") && seen[2].contains(r#""input":["a","b"]"#));
        assert!(seen[3].contains(r#""stream":false"#) && seen[3].contains(r#""num_ctx":8192"#));
        assert!(seen[3].contains(r#""format":{"type":"object"}"#));
        assert!(!seen[4].contains("format"));
    }

    #[test]
    fn wrong_embedding_count_is_an_error() {
        let (url, server) = fake_server(vec![(200, r#"{"embeddings":[[1.0]]}"#.into())]);
        let c = OllamaClient::new(&url).expect("client");
        assert!(c.embed("m", &["a".into(), "b".into()]).is_err());
        server.join().expect("server");
    }

    #[test]
    fn not_running_is_reported_as_unavailable() {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .expect("port")
            .port();
        let c = OllamaClient::new(&format!("http://127.0.0.1:{port}")).expect("client");
        assert!(matches!(c.version(), Err(CoreError::AiUnavailable(_))));
    }
}
