//! Observe the local sender only. Incoming traffic and heartbeats may continue
//! even when an encoder has stopped delivering packets.
use super::{counter, video_out, videos};
use serde_json::Value;
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_secs(3);
const MAX_WAIT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Monitor {
    pending: Option<(u64, Instant)>,
    query: u64,
    next: Option<Instant>,
    previous: Option<(Instant, u64)>,
    stagnant: u8,
}

impl Monitor {
    pub fn busy(&self) -> bool { self.pending.is_some() }

    pub fn reset(&mut self) {
        self.previous = None;
        self.stagnant = 0;
        // Retain the native callback lease until it actually returns.
    }

    pub fn poll(&mut self, now: Instant, active: bool) -> Option<u64> {
        if !active || self.busy() || self.next.is_some_and(|at| now < at) {
            return None;
        }
        self.query = self.query.checked_add(1)?;
        self.pending = Some((self.query, now));
        self.next = Some(now + INTERVAL);
        Some(self.query)
    }

    pub fn finish(&mut self, query: u64, now: Instant, packets: Option<u64>) -> bool {
        let Some((id, at)) = self.pending else { return false };
        if id != query { return false; }
        self.pending = None;
        let Some(current) = packets.filter(|_| now.saturating_duration_since(at) < MAX_WAIT) else {
            self.reset();
            return false;
        };
        let prior = self.previous.replace((at, current));
        if prior.is_some_and(|(last, previous)| current == previous
            && at.saturating_duration_since(last) <= INTERVAL * 2) {
            self.stagnant = self.stagnant.saturating_add(1);
        } else {
            self.stagnant = 0;
        }
        self.stagnant >= 3
    }
}

pub fn outgoing_packets(raw: &Value, screen: bool) -> Option<u64> {
    let out = &raw["outbound"];
    if !screen {
        return counter(&out["audio"]["packetsSent"]);
    }
    // Ignore inactive encoders, static desktops and streams with no demand.
    let mut total = None;
    for source in videos(out, "video") {
        let stream = video_out(source);
        if stream["fpsInput"].as_f64()? <= 0. || stream["targetBitrateBps"].as_f64()? <= 0. {
            continue;
        }
        total = Some(counter(&stream["packetsSent"])?.checked_add(total.unwrap_or(0))?);
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn require_three_stationary_intervals_of_the_active_sender() {
        let mut monitor = Monitor::default();
        let start = Instant::now();
        for (i, count) in [12, 12, 13, 13, 14, 14, 14, 14].into_iter().enumerate() {
            let now = start + INTERVAL * i as u32;
            let id = monitor.poll(now, true).unwrap();
            assert!(monitor.poll(now, true).is_none());
            let raw = json!({"transport":{"packetsReceived":i},"outbound":{"audio":{"packetsSent":count}}});
            assert_eq!(monitor.finish(id, now, outgoing_packets(&raw, false)), i == 7);
        }
    }

    #[test]
    fn missing_late_reset_or_idle_samples_cannot_trigger_reconnect() {
        let mut monitor = Monitor::default();
        let mut now = Instant::now();
        for i in 0..20 {
            assert!(monitor.poll(now, false).is_none());
            let id = monitor.poll(now, true).unwrap();
            assert!(!monitor.finish(id - 1, now, Some(1)));
            assert!(monitor.busy());
            let delay = if i % 4 == 0 { MAX_WAIT } else { Duration::ZERO };
            assert!(!monitor.finish(id, now + delay, (i % 5 != 0).then_some(1)));
            now += INTERVAL;
        }
    }

    #[test]
    fn video_requires_capture_and_demand_and_ignores_soundshare() {
        let mut raw = json!({"outbound":{"audio":{"packetsSent":200},"video":{
            "inputFrameRate":30,"targetMediaBitrate":200000,
            "substreams":[{"rtpStats":{"transmitted":{"packets":123}}}]}}});
        assert_eq!(outgoing_packets(&raw, true), Some(123));
        raw["outbound"]["video"]["inputFrameRate"] = json!(0);
        assert_eq!(outgoing_packets(&raw, true), None);
        raw["outbound"]["video"]["inputFrameRate"] = json!(30);
        raw["outbound"]["video"]["targetMediaBitrate"] = json!(0);
        assert_eq!(outgoing_packets(&raw, true), None);
        assert_eq!(outgoing_packets(&json!({"transport":{"packetsSent":150}}), false), None);
    }
}
