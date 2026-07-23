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
    pub duration_underwrites: usize,
    /// Cycles where an input ring could not supply a full `duration` block and
    /// had to be zero-filled (source starved / under-delivering).
    pub input_underruns: usize,
    /// Cycles where an input ring was full and had to drop the oldest samples
    /// (source over-delivering faster than it is drained).
    pub input_overruns: usize,
    pub timing_sum: u64,
    pub timing_count: usize,
}

impl Stats {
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
        self.duration_underwrites += mem::take(&mut other.duration_underwrites);
        self.input_underruns += mem::take(&mut other.input_underruns);
        self.input_overruns += mem::take(&mut other.input_overruns);
        self.timing_sum += mem::take(&mut other.timing_sum);
        self.timing_count += mem::take(&mut other.timing_count);
    }

    /// Report statistics to the tracing logger.
    pub fn report(&mut self) {
        if self.non_ready > 0 {
            tracing::warn!(self.non_ready, ?self.non_ready_set);
            self.non_ready = 0;
            self.non_ready_set.clear();
        }

        if self.signal_error > 0 || self.signal_ok > 0 {
            tracing::warn!(self.signal_error, self.signal_ok, ?self.signal_error_set, ?self.signal_ok_set);
            self.signal_error = 0;
            self.signal_error_set.clear();
            self.signal_ok = 0;
            self.signal_ok_set.clear();
        }

        if self.not_self_triggered > 0 {
            tracing::warn!(self.not_self_triggered);
            self.not_self_triggered = 0;
        }

        if self.wrong_format > 0 {
            tracing::warn!(self.wrong_format);
            self.wrong_format = 0;
        }

        if self.duration_underwrites > 0 {
            tracing::warn!(self.duration_underwrites);
            self.duration_underwrites = 0;
        }

        if self.input_underruns > 0 || self.input_overruns > 0 {
            tracing::warn!(self.input_underruns, self.input_overruns);
            self.input_underruns = 0;
            self.input_overruns = 0;
        }

        if self.timing_count > 0 {
            let average_timing =
                Duration::from_nanos((self.timing_sum as f64 / self.timing_count as f64) as u64);
            tracing::warn!(self.timing_count, self.timing_sum, ?average_timing);
            self.timing_count = 0;
            self.timing_sum = 0;
        }
    }
}
