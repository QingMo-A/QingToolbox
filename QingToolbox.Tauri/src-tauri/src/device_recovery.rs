//! Per-peer discovery recovery. A missing phone must not restart everyone's
//! browser every 30 seconds, or postpone another peer's first recovery attempt.
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

const FIRST_RETRY: Duration = Duration::from_secs(30);
const MAX_RETRY: Duration = Duration::from_secs(300);

pub(crate) struct PeerHealth {
    pub key: String,
    pub missing: bool,
    pub authenticated_at: Option<Instant>,
}
struct Retry {
    authenticated_at: Option<Instant>,
    due: Instant,
    delay: Duration,
}
#[derive(Default)]
pub(crate) struct DiscoveryRecovery {
    peers: BTreeMap<String, Retry>,
}
impl DiscoveryRecovery {
    pub fn poll(
        &mut self,
        now: Instant,
        peers: &[PeerHealth],
        failed: &BTreeSet<String>,
    ) -> Vec<String> {
        self.peers
            .retain(|key, _| peers.iter().any(|peer| &peer.key == key));
        let mut due = Vec::new();
        for peer in peers {
            let requested = failed.contains(&peer.key);
            let recovered = self.peers.get(&peer.key).is_some_and(|retry| {
                !peer.missing
                    && !requested
                    && peer.authenticated_at.is_some_and(|at| {
                        retry
                            .authenticated_at
                            .map_or(true, |previous| at > previous)
                    })
            });
            if recovered {
                self.peers.remove(&peer.key);
            }
            if !self.peers.contains_key(&peer.key) && !peer.missing && !requested {
                continue;
            }
            let retry = self.peers.entry(peer.key.clone()).or_insert_with(|| Retry {
                authenticated_at: peer.authenticated_at,
                due: if requested { now } else { now + FIRST_RETRY },
                delay: if requested {
                    FIRST_RETRY
                } else {
                    FIRST_RETRY * 2
                },
            });
            // Repeated failures do NOT move the deadline back or reset backoff.
            if now >= retry.due {
                due.push(peer.key.clone());
                retry.due = now + retry.delay;
                retry.delay = (retry.delay * 2).min(MAX_RETRY);
            }
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn peer(key: &str, missing: bool, authenticated_at: Option<Instant>) -> PeerHealth {
        PeerHealth {
            key: key.into(),
            missing,
            authenticated_at,
        }
    }
    #[test]
    fn absent_peer_backs_off_and_caps_instead_of_refreshing_every_30_seconds() {
        let mut recovery = DiscoveryRecovery::default();
        let now = Instant::now();
        let peers = [peer("offline", true, None)];
        let mut attempts = Vec::new();
        for second in 0..=1200 {
            if !recovery
                .poll(now + Duration::from_secs(second), &peers, &BTreeSet::new())
                .is_empty()
            {
                attempts.push(second);
            }
        }
        assert_eq!(attempts, [30, 90, 210, 450, 750, 1050]);
    }
    #[test]
    fn repeated_transport_failure_is_coalesced_but_another_peer_can_recover_immediately() {
        let mut recovery = DiscoveryRecovery::default();
        let now = Instant::now();
        let peers = [peer("a", true, None), peer("b", false, Some(now))];
        let failed = BTreeSet::from(["a".into()]);
        assert_eq!(recovery.poll(now, &peers, &failed), ["a"]);
        for second in 1..30 {
            assert!(recovery
                .poll(now + Duration::from_secs(second), &peers, &failed)
                .is_empty());
        }
        assert_eq!(
            recovery.poll(now + Duration::from_secs(30), &peers, &failed),
            ["a"]
        );
        assert_eq!(
            recovery.poll(
                now + Duration::from_secs(31),
                &peers,
                &BTreeSet::from(["b".into()])
            ),
            ["b"]
        );
    }
    #[test]
    fn only_new_authenticated_success_resets_recovery_and_revoked_peers_are_removed() {
        let mut recovery = DiscoveryRecovery::default();
        let now = Instant::now();
        let peers = [peer("a", false, Some(now))];
        assert_eq!(
            recovery.poll(now, &peers, &BTreeSet::from(["a".into()])),
            ["a"]
        );
        recovery.poll(now + Duration::from_secs(1), &peers, &BTreeSet::new());
        assert_eq!(
            recovery.peers.len(),
            1,
            "old online TTL is not proof of recovery"
        );
        recovery.poll(
            now + Duration::from_secs(2),
            &[peer("a", false, Some(now + Duration::from_secs(2)))],
            &BTreeSet::new(),
        );
        assert!(recovery.peers.is_empty());
        recovery.poll(
            now + Duration::from_secs(3),
            &[peer("a", true, None)],
            &BTreeSet::new(),
        );
        recovery.poll(now + Duration::from_secs(4), &[], &BTreeSet::new());
        assert!(recovery.peers.is_empty());
    }
}
