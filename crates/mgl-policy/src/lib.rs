//! Transfer policy from Maglev v1.8. The host supplies observations, evaluates a
//! whole snapshot and applies holds **before** clearing obsolete ones.
//! All functions are pure. They do not open sockets, schedule timers or inspect files.

mod admission;
pub mod network;
mod schedule;
pub mod scheduler;
mod storage_guard;
pub use admission::*;
pub use schedule::*;
pub use storage_guard::*;

/// Snapshot of the default network. Unknown differs from observed disconnection.
#[derive(Debug, Clone, Copy, Default)]
pub enum Link {
    #[default]
    Unknown,
    Offline,
    Connected {
        metered: bool,
        vpn: bool,
        captive_portal: bool,
    },
}

/// Inputs to Maglev's NetworkRules.kt. The Wi-Fi setting means unmetered.
#[derive(Debug, Clone, Copy, Default)]
pub struct NetworkPolicy {
    pub wifi_only: bool,
    pub vpn_only: bool,
    pub seed_on_metered: bool,
}

/// Simultaneous holds from one reading. A user pause is independent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Holds {
    pub vpn_required: bool,
    pub captive_portal: bool,
    pub offline: bool,
    pub wifi_only: bool,
    pub seed_metered: bool,
}

impl NetworkPolicy {
    /// Missing network evidence keeps a required VPN blocked.
    pub fn holds(self, link: Link) -> Holds {
        let metered = matches!(link, Link::Connected { metered: true, .. });
        let offline = matches!(link, Link::Offline);
        Holds {
            vpn_required: self.vpn_only && !matches!(link, Link::Connected { vpn: true, .. }),
            captive_portal: matches!(
                link,
                Link::Connected {
                    captive_portal: true,
                    ..
                }
            ),
            offline,
            wifi_only: self.wifi_only && (metered || offline),
            seed_metered: !self.seed_on_metered && metered,
        }
    }
}

impl Holds {
    /// Maglev applies its offline tag to URL downloads only.
    pub fn blocks_http(self) -> bool {
        self.offline || self.blocks_torrent(false)
    }

    /// Closing a torrent's data stream alone does not disable discovery.
    /// When VPN is required the host must also suppress the network session.
    pub fn blocks_torrent(self, seeding: bool) -> bool {
        self.vpn_required || self.captive_portal || self.wifi_only || (seeding && self.seed_metered)
    }
}

/// Transient statuses from AutoRetryWorker.kt. Connection errors and stalls
/// also qualify independently. Callers own delayed retries and cancellation.
pub fn retryable_status(status: u16) -> bool {
    matches!(status, 408 | 429 | 500 | 502 | 503 | 504)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocked_network_changes() {
        let policy = NetworkPolicy {
            wifi_only: true,
            vpn_only: true,
            seed_on_metered: false,
        };
        assert!(policy.holds(Link::Unknown).vpn_required);
        assert!(policy.holds(Link::Offline).wifi_only);
        let blocked = policy.holds(Link::Connected {
            metered: true,
            vpn: false,
            captive_portal: true,
        });
        assert!(
            blocked.vpn_required
                && blocked.wifi_only
                && blocked.captive_portal
                && blocked.seed_metered
        );
        assert_eq!(
            policy.holds(Link::Connected {
                metered: false,
                vpn: true,
                captive_portal: false
            }),
            Holds::default()
        );
        let policy = NetworkPolicy::default();
        let offline = policy.holds(Link::Offline);
        assert!(offline.blocks_http());
        assert!(!offline.blocks_torrent(false));
        let mobile = policy.holds(Link::Connected {
            metered: true,
            vpn: false,
            captive_portal: false,
        });
        assert!(!mobile.blocks_http());
        assert!(!mobile.blocks_torrent(false));
        assert!(mobile.blocks_torrent(true));
    }

    #[test]
    fn retries_are_bounded_to_transient_statuses() {
        let allowed: Vec<_> = (100..600).filter(|&s| retryable_status(s)).collect();
        assert_eq!(allowed, [408, 429, 500, 502, 503, 504]);
    }
}
