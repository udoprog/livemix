use core::mem;
use core::time::Duration;

use std::collections::HashSet;

/// Efficiently collected processing statistics.
#[derive(Debug, Default)]
pub struct Stats {
    pub non_ready: usize,
    pub non_ready_set: HashSet<u32>,
    pub not_self_triggered: usize,
    pub signal_error: usize,
    pub signal_error_set: HashSet<u32>,
    pub signal_ok: usize,
    pub signal_ok_set: HashSet<u32>,
    pub wrong_format: usize,
    pub timing_sum: u64,
    pub timing_count: usize,
    /// Whether to record *which* peers were involved, rather than only how
    /// many.
    ///
    /// Recording them hashes on the realtime path, once per peer per cycle, so
    /// it is opt-in: a caller that never calls [`Stats::report`] would be paying
    /// for sets nothing ever reads.
    pub track_peers: bool,
}

impl Stats {
    /// Construct statistics storage that records which peers were involved.
    ///
    /// Room for the expected peer set is reserved up front so observing a peer
    /// for the first time does not allocate from inside `end_process`.
    pub fn with_capacity(peers: usize) -> Self {
        Self {
            non_ready_set: HashSet::with_capacity(peers),
            signal_error_set: HashSet::with_capacity(peers),
            signal_ok_set: HashSet::with_capacity(peers),
            track_peers: true,
            ..Self::default()
        }
    }

    /// Construct statistics that count events without identifying the peers.
    ///
    /// For clients that never call [`Stats::report`]: the counts still drive
    /// their health reporting, and nothing hashes on the realtime path.
    pub fn counters_only() -> Self {
        Self::default()
    }

    /// Merge this statistics with another.
    pub fn merge(&mut self, other: &mut Self) {
        self.non_ready += mem::take(&mut other.non_ready);
        self.non_ready_set
            .extend(mem::take(&mut other.non_ready_set));
        self.not_self_triggered += mem::take(&mut other.not_self_triggered);
        self.signal_error += mem::take(&mut other.signal_error);
        self.signal_error_set
            .extend(mem::take(&mut other.signal_error_set));
        self.signal_ok += mem::take(&mut other.signal_ok);
        self.signal_ok_set
            .extend(mem::take(&mut other.signal_ok_set));
        self.wrong_format += mem::take(&mut other.wrong_format);
        self.timing_sum += mem::take(&mut other.timing_sum);
        self.timing_count += mem::take(&mut other.timing_count);
    }

    /// Report statistics to the tracing logger.
    ///
    /// On the `livemix::schedule` target, so that the one filter which turns the
    /// scheduling diagnostic on turns all of it on. These counters are the other
    /// half of that picture: a node's activation record says where it stands
    /// *now*, and these say how often it has been woken for a cycle that was not
    /// its own (`not_self_triggered`) or has tried to wake a peer that would not
    /// take it (`signal_error`) since the last report.
    ///
    /// Every field is named rather than written as tracing's `self.field`
    /// shorthand: the shorthand and a `target:` cannot both be parsed by the
    /// same macro invocation.
    pub fn report(&mut self) {
        if self.non_ready > 0 {
            tracing::debug!(
                target: "livemix::schedule",
                non_ready = self.non_ready,
                non_ready_set = ?self.non_ready_set,
            );
            self.non_ready = 0;
            self.non_ready_set.clear();
        }

        if self.signal_error > 0 || self.signal_ok > 0 {
            tracing::debug!(
                target: "livemix::schedule",
                signal_error = self.signal_error,
                signal_ok = self.signal_ok,
                signal_error_set = ?self.signal_error_set,
                signal_ok_set = ?self.signal_ok_set,
            );
            self.signal_error = 0;
            self.signal_error_set.clear();
            self.signal_ok = 0;
            self.signal_ok_set.clear();
        }

        if self.not_self_triggered > 0 {
            tracing::debug!(
                target: "livemix::schedule",
                not_self_triggered = self.not_self_triggered,
            );
            self.not_self_triggered = 0;
        }

        if self.wrong_format > 0 {
            tracing::debug!(target: "livemix::schedule", wrong_format = self.wrong_format);
            self.wrong_format = 0;
        }

        if self.timing_count > 0 {
            let average_timing =
                Duration::from_nanos((self.timing_sum as f64 / self.timing_count as f64) as u64);

            tracing::debug!(
                target: "livemix::schedule",
                timing_count = self.timing_count,
                timing_sum = self.timing_sum,
                ?average_timing,
            );
            self.timing_count = 0;
            self.timing_sum = 0;
        }
    }
}
