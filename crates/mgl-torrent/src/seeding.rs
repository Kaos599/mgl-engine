//! Maglev v1.8 engine/tick.rs accounting, scoped to one transfer invocation.
use super::Options;
use anyhow::{Result, ensure};
use librqbit::{TorrentStats, TorrentStatsState};
use mgl_policy::scheduler::{
    SchedulerConfig, accumulate_seed_ms, ratio_or_time_limit_reached, uploaded_total,
};
use std::time::Instant;

impl Options {
    /// Check limits before submitting a job. In particular, non-finite floats
    /// cannot round-trip through the engine's JSON queue.
    pub fn validate_seed_limits(&self) -> Result<()> {
        ensure!(
            self.seed_ratio_limit.is_finite() && self.seed_ratio_limit >= 0.0,
            "seed ratio must be finite and nonnegative"
        );
        ensure!(
            self.seed || (self.seed_ratio_limit == 0.0 && self.seed_time_limit_mins == 0),
            "seed limits require seeding"
        );
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Accounting {
    base: u64,
    last_uploaded: u64,
    seeding_ms: u64,
    previous_seed_tick: Option<Instant>,
}

impl Accounting {
    /// Return total uploads and whether the transfer should finish. Uploads while
    /// downloading count, but the limits never interrupt unfinished pieces.
    pub fn observe(&mut self, opts: &Options, stats: &TorrentStats, now: Instant) -> (u64, bool) {
        let (uploaded, base, last) =
            uploaded_total(self.base, self.last_uploaded, stats.uploaded_bytes);
        self.base = base;
        self.last_uploaded = last;
        if !opts.seed {
            return (uploaded, stats.finished);
        }
        if !stats.finished || !matches!(stats.state, TorrentStatsState::Live) {
            self.previous_seed_tick = None;
            return (uploaded, false);
        }
        if let Some(prev) = self.previous_seed_tick.replace(now) {
            self.seeding_ms = accumulate_seed_ms(self.seeding_ms, now.duration_since(prev), true);
        }
        let ratio = if stats.progress_bytes == 0 {
            0.0
        } else {
            uploaded as f64 / stats.progress_bytes as f64
        };
        let limits = SchedulerConfig {
            max_active_downloads: 0,
            max_active_seeds: 0,
            stop_when_done: false,
            seed_ratio_limit: opts.seed_ratio_limit,
            seed_time_limit_mins: opts.seed_time_limit_mins,
        };
        (
            uploaded,
            ratio_or_time_limit_reached(ratio, (self.seeding_ms / 1000) as i64, &limits),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn complete() -> TorrentStats {
        TorrentStats {
            state: TorrentStatsState::Live,
            file_progress: vec![100],
            error: None,
            progress_bytes: 100,
            uploaded_bytes: 0,
            total_bytes: 100,
            finished: true,
            live: None,
        }
    }

    #[test]
    fn default_stop_unbounded_seed_and_old_queue_records() {
        let mut accounting = Accounting::default();
        let now = Instant::now();
        let mut stats = complete();
        stats.uploaded_bytes = 1_000_000;
        assert!(accounting.observe(&Options::default(), &stats, now).1);
        let legacy: Options = serde_json::from_str(r#"{"seed":true}"#).unwrap();
        assert!(legacy.validate_seed_limits().is_ok());
        assert!(!accounting.observe(&legacy, &stats, now).1);
    }

    #[test]
    fn invalid_limits_rejected_before_acquiring_storage() {
        for ratio in [f64::INFINITY, f64::NAN, -0.25] {
            let opts = Options {
                seed: true,
                seed_ratio_limit: ratio,
                ..Default::default()
            };
            assert!(opts.validate_seed_limits().is_err());
        }
        let opts = Options {
            seed_time_limit_mins: 1,
            ..Default::default()
        };
        assert!(opts.validate_seed_limits().is_err());
    }

    #[test]
    fn ratio_counts_earlier_uploads_but_stops_only_after_completion() {
        let mut accounting = Accounting::default();
        let opts = Options {
            seed: true,
            seed_ratio_limit: 1.5,
            seed_time_limit_mins: 40,
            ..Default::default()
        };
        let mut stats = complete();
        let now = Instant::now();
        stats.finished = false;
        stats.progress_bytes = 25;
        stats.uploaded_bytes = 125;
        assert_eq!(accounting.observe(&opts, &stats, now), (125, false));
        stats.finished = true;
        stats.progress_bytes = 100;
        stats.uploaded_bytes = 24; // rqbit reset its counter on returning to live.
        assert_eq!(accounting.observe(&opts, &stats, now), (149, false));
        stats.uploaded_bytes = 25;
        assert_eq!(accounting.observe(&opts, &stats, now), (150, true));
        stats.progress_bytes = 0;
        assert!(!accounting.observe(&opts, &stats, now).1);
    }

    #[test]
    fn time_limit_counts_only_active_seeding_and_caps_suspension() {
        let mut accounting = Accounting::default();
        let opts = Options {
            seed: true,
            seed_ratio_limit: 10.0,
            seed_time_limit_mins: 1,
            ..Default::default()
        };
        let mut stats = complete();
        let now = Instant::now();
        let mut tick = |stats: &TorrentStats, s| {
            accounting
                .observe(&opts, stats, now + Duration::from_secs(s))
                .1
        };
        stats.finished = false;
        assert!(!tick(&stats, 0));
        stats.finished = true;
        assert!(!tick(&stats, 100));
        assert!(!tick(&stats, 200)); // Suspended gap counts for at most 5 seconds.
        stats.state = TorrentStatsState::Paused;
        assert!(!tick(&stats, 500));
        stats.state = TorrentStatsState::Live;
        for s in (600..=650).step_by(5) {
            assert!(!tick(&stats, s));
        }
        assert!(!tick(&stats, 654));
        assert!(tick(&stats, 655));
    }
}
