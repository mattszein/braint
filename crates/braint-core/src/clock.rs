//! Lock-free packed 64-bit Hybrid Logical Clock (`HlcClock`).
//!
//! Upper 48 bits: UTC-0 Unix epoch milliseconds.
//! Lower 16 bits: logical counter for sub-millisecond causal ordering.

use crate::error::{CoreError, Result};
use braint_proto::{DeviceId, Hlc, HlcStamp};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Default maximum future drift tolerated from remote peers (60 seconds).
pub const DEFAULT_MAX_DRIFT_MS: u64 = 60_000;

/// Lock-free Hybrid Logical Clock backed by a single [`AtomicU64`].
pub struct HlcClock {
    device_id: DeviceId,
    state: AtomicU64,
    max_drift_ms: u64,
}

impl HlcClock {
    /// Create a clock for `device_id` initialized at `Hlc::ZERO` with the default 60s drift guard.
    pub fn new(device_id: DeviceId) -> Self {
        Self::with_initial(device_id, Hlc::ZERO)
    }

    /// Create a clock seeded from a persisted high-water [`Hlc`].
    pub fn with_initial(device_id: DeviceId, initial: Hlc) -> Self {
        Self {
            device_id,
            state: AtomicU64::new(initial.as_u64()),
            max_drift_ms: DEFAULT_MAX_DRIFT_MS,
        }
    }

    /// Create a clock with a custom future-drift sanity guard in milliseconds.
    pub fn with_max_drift_ms(device_id: DeviceId, max_drift_ms: u64) -> Self {
        Self {
            device_id,
            state: AtomicU64::new(Hlc::ZERO.as_u64()),
            max_drift_ms,
        }
    }

    /// Return the device ID associated with this clock.
    pub fn device_id(&self) -> DeviceId {
        self.device_id
    }

    /// Snapshot the current clock state without advancing it.
    pub fn current(&self) -> Hlc {
        Hlc(self.state.load(Ordering::SeqCst))
    }

    /// Advance the clock using the system UTC-0 wall clock.
    pub fn now(&self) -> Hlc {
        self.now_at(system_time_ms())
    }

    /// Advance the clock using an explicit `physical_ms` timestamp (deterministic for testing).
    pub fn now_at(&self, physical_ms: u64) -> Hlc {
        let phys = physical_ms.min(Hlc::MAX_PHYSICAL_MS);
        let mut cur = self.state.load(Ordering::SeqCst);
        loop {
            let last = Hlc(cur);
            let l_ms = last.physical_ms();
            let l_cnt = last.logical();

            let next = if phys > l_ms {
                Hlc::pack(phys, 0)
            } else if l_cnt < u16::MAX {
                Hlc::pack(l_ms, l_cnt + 1)
            } else {
                // Logical counter saturated within the same millisecond: carry into physical_ms + 1.
                Hlc::pack((l_ms + 1).min(Hlc::MAX_PHYSICAL_MS), 0)
            };

            match self.state.compare_exchange_weak(
                cur,
                next.as_u64(),
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return next,
                Err(actual) => cur = actual,
            }
        }
    }

    /// Merge a remote [`Hlc`] using the system UTC-0 wall clock, enforcing the future-drift guard.
    pub fn receive(&self, remote: Hlc) -> Result<Hlc> {
        self.receive_at(remote, system_time_ms())
    }

    /// Merge a remote [`Hlc`] against an explicit `physical_ms` timestamp.
    pub fn receive_at(&self, remote: Hlc, physical_ms: u64) -> Result<Hlc> {
        let phys = physical_ms.min(Hlc::MAX_PHYSICAL_MS);
        let r_ms = remote.physical_ms();
        let r_cnt = remote.logical();

        if r_ms > phys.saturating_add(self.max_drift_ms) {
            return Err(CoreError::ClockDrift {
                remote_ms: r_ms,
                local_ms: phys,
                max_drift_ms: self.max_drift_ms,
            });
        }

        let mut cur = self.state.load(Ordering::SeqCst);
        loop {
            let last = Hlc(cur);
            let l_ms = last.physical_ms();
            let l_cnt = last.logical();

            let next = if phys > l_ms && phys > r_ms {
                Hlc::pack(phys, 0)
            } else if l_ms == r_ms {
                let max_cnt = l_cnt.max(r_cnt);
                if max_cnt < u16::MAX {
                    Hlc::pack(l_ms, max_cnt + 1)
                } else {
                    Hlc::pack((l_ms + 1).min(Hlc::MAX_PHYSICAL_MS), 0)
                }
            } else if l_ms > r_ms {
                if l_cnt < u16::MAX {
                    Hlc::pack(l_ms, l_cnt + 1)
                } else {
                    Hlc::pack((l_ms + 1).min(Hlc::MAX_PHYSICAL_MS), 0)
                }
            } else if r_cnt < u16::MAX {
                Hlc::pack(r_ms, r_cnt + 1)
            } else {
                Hlc::pack((r_ms + 1).min(Hlc::MAX_PHYSICAL_MS), 0)
            };

            match self.state.compare_exchange_weak(
                cur,
                next.as_u64(),
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return Ok(next),
                Err(actual) => cur = actual,
            }
        }
    }

    /// Advance the clock and return an [`HlcStamp`] tagged with this device's ID.
    pub fn stamp(&self) -> HlcStamp {
        HlcStamp {
            hlc: self.now(),
            device: self.device_id,
        }
    }
}

fn system_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn monotonic_advance_across_ms() {
        let clock = HlcClock::new(DeviceId::generate());
        let a = clock.now_at(1_000);
        let b = clock.now_at(1_005);
        assert_eq!(a, Hlc::pack(1_000, 0));
        assert_eq!(b, Hlc::pack(1_005, 0));
        assert!(b > a);
    }

    #[test]
    fn same_ms_increments_logical_counter() {
        let clock = HlcClock::new(DeviceId::generate());
        let a = clock.now_at(2_000);
        let b = clock.now_at(2_000);
        let c = clock.now_at(2_000);
        assert_eq!(a, Hlc::pack(2_000, 0));
        assert_eq!(b, Hlc::pack(2_000, 1));
        assert_eq!(c, Hlc::pack(2_000, 2));
    }

    #[test]
    fn backward_clock_jump_stays_monotonic() {
        let clock = HlcClock::new(DeviceId::generate());
        let a = clock.now_at(5_000);
        let b = clock.now_at(4_000);
        let c = clock.now_at(3_000);
        assert_eq!(a, Hlc::pack(5_000, 0));
        assert_eq!(b, Hlc::pack(5_000, 1));
        assert_eq!(c, Hlc::pack(5_000, 2));
        assert!(b > a && c > b);
    }

    #[test]
    fn receive_remote_ahead_within_drift_advances_causally() {
        let clock = HlcClock::new(DeviceId::generate());
        let local = clock.now_at(10_000);
        let remote = Hlc::pack(15_000, 7);
        let merged = clock.receive_at(remote, 10_000).unwrap();
        assert_eq!(merged, Hlc::pack(15_000, 8));
        assert!(merged > local && merged > remote);
    }

    #[test]
    fn receive_same_ms_uses_max_counter_plus_one() {
        let clock = HlcClock::new(DeviceId::generate());
        clock.now_at(10_000);
        clock.now_at(10_000); // (10_000, 1)

        // Remote has higher counter at same ms.
        let merged = clock.receive_at(Hlc::pack(10_000, 9), 10_000).unwrap();
        assert_eq!(merged, Hlc::pack(10_000, 10));

        // Remote has lower counter at same ms.
        let merged2 = clock.receive_at(Hlc::pack(10_000, 3), 10_000).unwrap();
        assert_eq!(merged2, Hlc::pack(10_000, 11));
    }

    #[test]
    fn receive_remote_behind_local_increments_local() {
        let clock = HlcClock::new(DeviceId::generate());
        let local = clock.now_at(20_000);
        let remote = Hlc::pack(12_000, 99);
        let merged = clock.receive_at(remote, 20_000).unwrap();
        assert_eq!(merged, Hlc::pack(20_000, 1));
        assert!(merged > local && merged > remote);
    }

    #[test]
    fn receive_rejects_excessive_future_drift() {
        let clock = HlcClock::with_max_drift_ms(DeviceId::generate(), 60_000);
        let local = clock.now_at(100_000);

        // Exactly at limit (100_000 + 60_000 = 160_000) succeeds.
        assert!(clock.receive_at(Hlc::pack(160_000, 0), 100_000).is_ok());

        // Over limit (160_001) fails and does not poison local state.
        let err = clock
            .receive_at(Hlc::pack(200_000, 0), 100_000)
            .unwrap_err();
        assert!(matches!(err, CoreError::ClockDrift { .. }));
        assert!(clock.current() >= local);
        assert!(clock.current().physical_ms() <= 160_000);
    }

    #[test]
    fn counter_overflow_carries_to_next_ms() {
        let clock = HlcClock::with_initial(DeviceId::generate(), Hlc::pack(5_000, u16::MAX));
        let next = clock.now_at(5_000);
        assert_eq!(next, Hlc::pack(5_001, 0));

        let clock2 = HlcClock::new(DeviceId::generate());
        let merged = clock2
            .receive_at(Hlc::pack(8_000, u16::MAX), 5_000)
            .unwrap();
        assert_eq!(merged, Hlc::pack(8_001, 0));
    }

    #[test]
    fn concurrent_threads_produce_strictly_unique_hlcs() {
        let clock = Arc::new(HlcClock::new(DeviceId::generate()));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let c = Arc::clone(&clock);
            handles.push(thread::spawn(move || {
                let mut out = Vec::with_capacity(500);
                for _ in 0..500 {
                    out.push(c.now_at(1_000));
                }
                out
            }));
        }

        let mut all = BTreeSet::new();
        for h in handles {
            let vals = h.join().unwrap();
            // Each thread must observe strictly increasing values.
            for win in vals.windows(2) {
                assert!(win[1] > win[0]);
            }
            all.extend(vals);
        }
        assert_eq!(all.len(), 8 * 500);
    }
}
