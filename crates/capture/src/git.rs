//! Git metadata for registered projects, read through the `git` CLI.
//!
//! Only metadata is read: the checked-out branch, and per commit its hash,
//! commit time and the first line of its message. Source files and diffs are
//! never read. The CLI is used (rather than a Git library) because it is
//! already installed wherever repositories are worked on, supports every
//! repository format Git itself supports, and adds no native dependency.
//!
//! Hardening: commands run with `core.fsmonitor` disabled (a repository's
//! config could otherwise make Git execute a program), optional locks
//! disabled (never contends with the user's own Git), no terminal prompts,
//! no pager, no console window, and a timeout.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::time::Timestamp;

/// One commit's metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitInfo {
    pub hash: String,
    pub committed_at: Timestamp,
    pub summary: String,
}

const FIELD_SEP: char = '\u{1f}';
const RECORD_SEP: char = '\u{1e}';
const LOG_FORMAT: &str = "--format=%H%x1f%ct%x1f%s%x1e";
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_SUMMARY_CHARS: usize = 300;

/// Whether `path` is the root of a Git working tree (has a `.git` dir or file).
pub fn is_repository(path: &Path) -> bool {
    path.join(".git").exists()
}

/// Parse `git log` output produced with the internal log format.
/// Malformed records are skipped.
pub fn parse_log(output: &str) -> Vec<CommitInfo> {
    output
        .split(RECORD_SEP)
        .filter_map(|record| {
            let record = record.trim_matches(|c: char| c == '\n' || c == '\r');
            if record.is_empty() {
                return None;
            }
            let mut fields = record.splitn(3, FIELD_SEP);
            let hash = fields.next()?.trim();
            let secs: i64 = fields.next()?.trim().parse().ok()?;
            let summary = fields.next().unwrap_or("").trim();
            let valid_hash =
                (7..=64).contains(&hash.len()) && hash.chars().all(|c| c.is_ascii_hexdigit());
            valid_hash.then(|| CommitInfo {
                hash: hash.to_lowercase(),
                committed_at: Timestamp::from_unix_seconds(secs),
                summary: summary.chars().take(MAX_SUMMARY_CHARS).collect(),
            })
        })
        .collect()
}

/// Interpret `git rev-parse --abbrev-ref HEAD` output.
pub fn parse_branch(output: &str, head_hash: Option<&str>) -> Option<String> {
    let b = output.trim();
    if b.is_empty() {
        None
    } else if b == "HEAD" {
        let short = head_hash.map_or("unknown", |h| &h[..h.len().min(7)]);
        Some(format!("detached@{short}"))
    } else {
        Some(b.to_owned())
    }
}

fn git(repo: &Path, args: &[&str]) -> CoreResult<String> {
    let mut cmd = Command::new("git");
    cmd.arg("--no-pager")
        .args(["-c", "core.fsmonitor=false", "-c", "core.quotepath=off"])
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|_| CoreError::UnsupportedPlatform {
        feature: "Git integration (the git executable could not be started)",
        platform: "this system",
    })?;
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CoreError::Internal("git timed out".into()));
            }
            Err(e) => return Err(CoreError::Internal(format!("git wait failed: {e}"))),
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|e| CoreError::Internal(format!("git output failed: {e}")))?;
    if !output.status.success() {
        return Err(CoreError::Internal(format!(
            "git {} failed",
            args.first().unwrap_or(&"")
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Current HEAD commit hash, or `None` for an empty repository.
pub fn head(repo: &Path) -> CoreResult<Option<String>> {
    match git(repo, &["rev-parse", "--verify", "-q", "HEAD"]) {
        Ok(out) => Ok(Some(out.trim().to_lowercase()).filter(|h| !h.is_empty())),
        Err(CoreError::Internal(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Checked-out branch name.
pub fn current_branch(repo: &Path) -> CoreResult<Option<String>> {
    let head = head(repo)?;
    let out = git(repo, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    Ok(parse_branch(&out, head.as_deref()))
}

/// The most recent `limit` commits reachable from HEAD.
pub fn recent_commits(repo: &Path, limit: u32) -> CoreResult<Vec<CommitInfo>> {
    if head(repo)?.is_none() {
        return Ok(Vec::new());
    }
    let n = format!("-n{}", limit.clamp(1, 1_000));
    let out = git(repo, &["log", &n, "--no-color", LOG_FORMAT])?;
    Ok(parse_log(&out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_log_records() {
        let out = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\u{1f}1700000000\u{1f}Fix: thing\u{1e}\n\
                   BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB\u{1f}1700000100\u{1f}Summary with \u{1f} sep\u{1e}\n";
        let commits = parse_log(out);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].committed_at, Timestamp(1_700_000_000_000));
        assert_eq!(commits[0].summary, "Fix: thing");
        assert_eq!(commits[1].hash, "b".repeat(40), "hashes are lower-cased");
        assert_eq!(commits[1].summary, "Summary with \u{1f} sep");
    }

    #[test]
    fn skips_malformed_records() {
        let out = "nothex\u{1f}1\u{1f}x\u{1e}abc1234\u{1f}notanumber\u{1f}y\u{1e}\u{1e}";
        assert!(parse_log(out).is_empty());
        assert!(parse_log("").is_empty());
    }

    #[test]
    fn branch_parsing() {
        assert_eq!(parse_branch("main\n", None).as_deref(), Some("main"));
        assert_eq!(
            parse_branch("HEAD", Some("abcdef0123")).as_deref(),
            Some("detached@abcdef0")
        );
        assert_eq!(parse_branch("", None), None);
    }

    /// Exercises the real `git` executable against a throwaway repository.
    #[test]
    fn reads_metadata_from_a_real_repository() {
        if Command::new("git").arg("--version").output().is_err() {
            return; // git not installed: nothing to test
        }
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let run = |args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(repo)
                .args(args)
                .env("GIT_AUTHOR_NAME", "Fixture")
                .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
                .env("GIT_COMMITTER_NAME", "Fixture")
                .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        run(&["init", "-q", "-b", "fixture-branch"]);
        assert!(is_repository(repo));
        assert_eq!(head(repo).unwrap(), None, "empty repository has no HEAD");
        assert!(recent_commits(repo, 10).unwrap().is_empty());
        run(&[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "First fixture commit",
        ]);
        run(&[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "Second fixture commit\n\nbody text is not read",
        ]);
        let commits = recent_commits(repo, 10).unwrap();
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].summary, "Second fixture commit");
        assert_eq!(Some(commits[0].hash.clone()), head(repo).unwrap());
        assert_eq!(
            current_branch(repo).unwrap().as_deref(),
            Some("fixture-branch")
        );
    }
}
