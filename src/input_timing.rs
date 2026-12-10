//! Bounded, local input timing. This does not measure network/game/display latency.
use std::{collections::VecDeque, time::Instant};

#[derive(Default)]
pub(crate) struct InputTiming {
    generation: u64,
    pending: Option<Instant>,
    samples: VecDeque<(Instant, f64, f64)>,
}

pub(crate) struct InputBatch {
    generation: u64,
    received: Instant,
    mapped: Instant,
}

#[derive(Clone, Copy, Debug)]
pub struct TimingSnapshot {
    pub batches: usize,
    pub map_mean_ms: f64,
    pub send_mean_ms: f64,
    pub send_p95_ms: f64,
}

impl InputTiming {
    pub(crate) fn received(&mut self, at: Instant) {
        // Oldest event in this packet, so a burst cannot hide its queueing time.
        self.pending.get_or_insert(at);
    }
    pub(crate) fn clear(&mut self) {
        self.pending = None; self.samples.clear(); self.generation = self.generation.wrapping_add(1);
    }
    pub(crate) fn mapped(&mut self, at: Instant) -> Option<InputBatch> {
        self.pending.take().map(|received| InputBatch { generation: self.generation, received, mapped: at })
    }
    pub(crate) fn handoff(&mut self, batch: Option<InputBatch>, at: Instant) {
        if let Some(batch) = batch {
            if batch.generation != self.generation { return; }
            if self.samples.len() == 512 { self.samples.pop_front(); }
            self.samples.push_back((at,
                batch.mapped.saturating_duration_since(batch.received).as_secs_f64() * 1000.0,
                at.saturating_duration_since(batch.received).as_secs_f64() * 1000.0));
        }
    }
    pub(crate) fn snapshot(&self, at: Instant) -> Option<TimingSnapshot> {
        let samples: Vec<_> = self.samples.iter()
            .filter(|(t, _, _)| at.saturating_duration_since(*t).as_secs_f64() <= 5.0).collect();
        if samples.is_empty() { return None; }
        let n = samples.len();
        let mut send: Vec<_> = samples.iter().map(|s| s.2).collect();
        send.sort_by(f64::total_cmp);
        Some(TimingSnapshot {
            batches: n,
            map_mean_ms: samples.iter().map(|s| s.1).sum::<f64>() / n as f64,
            send_mean_ms: send.iter().sum::<f64>() / n as f64,
            send_p95_ms: send[(n * 95).div_ceil(100).saturating_sub(1)],
        })
    }
}

/// Deadline scheduling avoids systematically skipping nearly-on-time 1ms ticks.
/// A delayed tick sends once, then advances past missed deadlines without a burst.
#[derive(Default)]
pub(crate) struct InputSchedule { next_us: u128, hz: u32 }
impl InputSchedule {
    pub(crate) fn due(&mut self, now_us: u128, hz: u32) -> bool {
        let hz = hz.clamp(30, 1000);
        let period = 1_000_000u128 / hz as u128;
        if hz != self.hz { self.hz = hz; self.next_us = now_us; }
        if now_us < self.next_us { return false; }
        self.next_us += ((now_us - self.next_us) / period + 1) * period;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn oldest_event_is_timed_once_and_idle_samples_expire() {
        let t = Instant::now(); let mut stats = InputTiming::default();
        assert!(stats.snapshot(t).is_none());
        stats.received(t); stats.received(t + Duration::from_millis(1));
        let b = stats.mapped(t + Duration::from_millis(2));
        stats.handoff(b, t + Duration::from_millis(3));
        let s = stats.snapshot(t + Duration::from_millis(4)).unwrap();
        assert_eq!((s.batches, s.map_mean_ms, s.send_mean_ms, s.send_p95_ms), (1,2.0,3.0,3.0));
        assert!(stats.mapped(t).is_none());
        assert!(stats.snapshot(t + Duration::from_secs(6)).is_none());
        stats.clear(); assert!(stats.snapshot(t).is_none());
    }
    #[test]
    fn timing_is_bounded_and_percentile_uses_nearest_rank() {
        let t = Instant::now(); let mut stats = InputTiming::default();
        for i in 0..1000 { stats.received(t); let b = stats.mapped(t); stats.handoff(b, t+Duration::from_micros(i)); }
        let s = stats.snapshot(t+Duration::from_millis(2)).unwrap();
        assert_eq!(s.batches,512); assert!((s.send_p95_ms-0.974).abs()<1e-9);
    }
    #[test]
    fn capture_reset_rejects_an_old_inflight_batch() {
        let t = Instant::now(); let mut stats = InputTiming::default();
        stats.received(t); let b = stats.mapped(t); stats.clear(); stats.handoff(b,t);
        assert!(stats.snapshot(t).is_none());
    }
    #[test]
    fn scheduling_tracks_deadlines_without_catchup_bursts() {
        let mut s = InputSchedule::default();
        assert!(s.due(0,1000)); assert!(!s.due(999,1000));
        assert!(s.due(2001,1000)); assert!(!s.due(2001,1000));
        assert!(s.due(3000,1000)); assert!(s.due(20000,1000));
        assert!(!s.due(20001,1000)); assert!(s.due(21000,1000));
        assert!(s.due(21001,120)); assert!(!s.due(22000,120));
        let mut s = InputSchedule::default();
        assert_eq!((0..1000).filter(|i| s.due(i*1000 + i%3*20,1000)).count(),1000);
    }
}
