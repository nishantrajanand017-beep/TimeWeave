//! Process-unique, time-ordered event identifiers.
//!
//! Format: `<utc-ms hex>-<process nonce hex>-<counter hex>`. Ids sort roughly by
//! creation time and never repeat within a process. They identify in-flight
//! events only; database rows use SQLite integer keys.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::time::Timestamp;

static COUNTER: AtomicU64 = AtomicU64::new(0);
static NONCE: OnceLock<u32> = OnceLock::new();

fn nonce() -> u32 {
    *NONCE.get_or_init(|| {
        // Process id mixed with start time: unique enough to tell processes apart.
        let pid = std::process::id();
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "only the low bits are wanted for mixing"
        )]
        let t = Timestamp::now().as_millis() as u32;
        pid.rotate_left(16) ^ t
    })
}

/// A new unique event id.
pub fn next_event_id() -> String {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:x}-{:x}-{:x}", Timestamp::now().as_millis(), nonce(), n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique() {
        let ids: std::collections::HashSet<_> = (0..1000).map(|_| next_event_id()).collect();
        assert_eq!(ids.len(), 1000);
    }
}
