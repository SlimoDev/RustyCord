//! Bounded raw video transport. Pixels never enter JSON snapshots or disk caches.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

pub const HEADER_LEN: usize = 36;
pub const MAX_STREAMS: usize = 4;
pub const MAX_WIDTH: u32 = 1280;
pub const MAX_HEIGHT: u32 = 720;
pub const MAX_FRAME_BYTES: usize = MAX_WIDTH as usize * MAX_HEIGHT as usize * 4;
pub const MAX_BUFFERED_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader {
    pub subscription_id: u64,
    pub sequence: u64,
    pub width: u32,
    pub height: u32,
    pub len: u32,
}
impl FrameHeader {
    pub fn validate(&self) -> Result<(), String> {
        if self.subscription_id == 0
            || self.sequence == 0
            || self.width == 0
            || self.height == 0
            || self.width > MAX_WIDTH
            || self.height > MAX_HEIGHT
        {
            return Err("Fotograma de vídeo fuera de los límites permitidos.".into());
        }
        // Check dimensions before multiplication, including hostile u32::MAX
        // headers; validation must never overflow before rejecting the frame.
        let expected = self.width as u64 * self.height as u64 * 4;
        if expected != self.len as u64 || expected > MAX_FRAME_BYTES as u64 {
            return Err("Fotograma de vídeo fuera de los límites permitidos.".into());
        }
        Ok(())
    }
    pub fn encode_header(&self) -> [u8; HEADER_LEN] {
        let mut bytes = [0u8; HEADER_LEN];
        bytes[0..4].copy_from_slice(b"NDVF");
        bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.subscription_id.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.sequence.to_le_bytes());
        bytes[24..28].copy_from_slice(&self.width.to_le_bytes());
        bytes[28..32].copy_from_slice(&self.height.to_le_bytes());
        bytes[32..36].copy_from_slice(&self.len.to_le_bytes());
        bytes
    }
}
pub fn decode_header(bytes: &[u8; HEADER_LEN]) -> Result<FrameHeader, String> {
    if &bytes[0..4] != b"NDVF" || bytes[4..8] != [1, 0, 0, 0] {
        return Err("Cabecera de vídeo no compatible.".into());
    }
    let header = FrameHeader {
        subscription_id: u64::from_le_bytes(bytes[8..16].try_into().unwrap()),
        sequence: u64::from_le_bytes(bytes[16..24].try_into().unwrap()),
        width: u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
        height: u32::from_le_bytes(bytes[28..32].try_into().unwrap()),
        len: u32::from_le_bytes(bytes[32..36].try_into().unwrap()),
    };
    header.validate()?;
    Ok(header)
}
#[derive(Debug)]
pub struct VideoFrame {
    pub subscription_id: u64,
    pub sequence: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}
impl VideoFrame {
    pub fn header(&self) -> Result<FrameHeader, String> {
        let header = FrameHeader {
            subscription_id: self.subscription_id,
            sequence: self.sequence,
            width: self.width,
            height: self.height,
            len: self
                .rgba
                .len()
                .try_into()
                .map_err(|_| "Fotograma demasiado grande.")?,
        };
        header.validate()?;
        Ok(header)
    }
}
// Keep at most one 720p frame of idle allocations across all active slots.
const MAX_SPARE_BYTES: usize = MAX_FRAME_BYTES;

/// Identifies one activation, even if the same subscription is later reopened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotKey {
    id: u64,
    activation: u64,
}

struct Slot {
    activation: u64,
    sequence: u64,
    frame: Option<VideoFrame>,
    spare: Vec<u8>,
}

/// All active subscriptions and their pending frames at one point in time.
/// Active IDs occupy a fixed array with zero for unused entries.
pub struct FrameBatch {
    pub active_ids: [u64; MAX_STREAMS],
    pub frames: [Option<(SlotKey, VideoFrame)>; MAX_STREAMS],
}

#[derive(Default)]
pub struct LatestFrames {
    slots: HashMap<u64, Slot>,
    bytes: usize,
    spare_bytes: usize,
    last_activation: u64,
}
pub type SharedVideoFrames = Arc<Mutex<LatestFrames>>;
impl LatestFrames {
    pub fn activate(&mut self, id: u64) -> bool {
        self.activate_slot(id).is_some()
    }
    pub fn activate_slot(&mut self, id: u64) -> Option<SlotKey> {
        if let Some(key) = self.key(id) {
            return Some(key);
        }
        if id == 0 || self.slots.len() >= MAX_STREAMS {
            return None;
        }
        let activation = self.last_activation.checked_add(1)?;
        self.last_activation = activation;
        self.slots.insert(
            id,
            Slot {
                activation,
                sequence: 0,
                frame: None,
                spare: Vec::new(),
            },
        );
        Some(SlotKey { id, activation })
    }
    pub fn remove(&mut self, id: u64) {
        if let Some(slot) = self.slots.remove(&id) {
            self.bytes -= slot.frame.map_or(0, |frame| frame.rgba.len());
            self.spare_bytes -= slot.spare.capacity();
        }
    }
    pub fn clear(&mut self) {
        self.slots.clear();
        self.bytes = 0;
        self.spare_bytes = 0;
    }
    pub fn active_ids(&self) -> Vec<u64> {
        self.slots.keys().copied().collect()
    }
    pub fn buffered_bytes(&self) -> usize {
        self.bytes
    }
    pub fn key(&self, id: u64) -> Option<SlotKey> {
        self.slots.get(&id).map(|slot| SlotKey {
            id,
            activation: slot.activation,
        })
    }
    /// A same-size buffer is already initialized. On a miss the producer
    /// resizes the empty vector outside the store lock before writing into it.
    pub fn take_buffer(&mut self, key: SlotKey, len: usize) -> Option<Vec<u8>> {
        let slot = self.slots.get_mut(&key.id)?;
        if slot.activation != key.activation {
            return None;
        }
        let spare = std::mem::take(&mut slot.spare);
        self.spare_bytes -= spare.capacity();
        (spare.len() == len).then_some(spare)
    }
    /// Consumers can return their storage after finishing IO or conversion.
    /// A detached slot cannot retain a buffer from its previous activation.
    pub fn recycle_buffer(&mut self, key: SlotKey, rgba: Vec<u8>) {
        let capacity = rgba.capacity();
        if capacity == 0 || capacity != rgba.len() || capacity > MAX_SPARE_BYTES {
            return;
        }
        let Some(slot) = self.slots.get_mut(&key.id) else {
            return;
        };
        if slot.activation != key.activation || slot.spare.capacity() == capacity {
            return;
        }
        let spare_bytes = self.spare_bytes - slot.spare.capacity() + capacity;
        if spare_bytes <= MAX_SPARE_BYTES && spare_bytes <= MAX_BUFFERED_BYTES - self.bytes {
            slot.spare = rgba;
            self.spare_bytes = spare_bytes;
        }
    }
    pub fn publish(&mut self, frame: VideoFrame) -> bool {
        let Some(key) = self.key(frame.subscription_id) else {
            return false;
        };
        self.publish_for_slot(key, frame)
    }
    pub fn publish_for_slot(&mut self, key: SlotKey, mut frame: VideoFrame) -> bool {
        if key.id != frame.subscription_id || frame.header().is_err() {
            return false;
        }
        let Some(slot) = self.slots.get_mut(&key.id) else {
            return false;
        };
        if slot.activation != key.activation || frame.sequence <= slot.sequence {
            return false;
        }
        let used = self.bytes - slot.frame.as_ref().map_or(0, |old| old.rgba.len());
        if frame.rgba.len() > MAX_BUFFERED_BYTES - used {
            return false;
        }
        if frame.rgba.capacity() != frame.rgba.len() {
            frame.rgba = frame.rgba.into_boxed_slice().into_vec();
        }
        self.bytes = used + frame.rgba.len();
        slot.sequence = frame.sequence;
        let replaced = slot.frame.replace(frame);
        // Optional reserves never take precedence over a new frame.
        if self.spare_bytes > MAX_BUFFERED_BYTES - self.bytes {
            self.clear_spares();
        }
        if let Some(old) = replaced {
            self.recycle_buffer(key, old.rgba);
        }
        true
    }
    pub fn take_batch(&mut self) -> FrameBatch {
        let mut batch = FrameBatch {
            active_ids: [0; MAX_STREAMS],
            frames: std::array::from_fn(|_| None),
        };
        for (index, (&id, slot)) in self.slots.iter_mut().enumerate() {
            batch.active_ids[index] = id;
            batch.frames[index] = slot.frame.take().map(|frame| {
                let key = SlotKey {
                    id,
                    activation: slot.activation,
                };
                (key, frame)
            });
        }
        self.bytes = 0;
        batch
    }
    pub fn drain(&mut self) -> Vec<VideoFrame> {
        self.take_batch()
            .frames
            .into_iter()
            .flatten()
            .map(|(_, frame)| frame)
            .collect()
    }
    pub fn discard_buffered(&mut self) {
        for slot in self.slots.values_mut() {
            slot.frame = None;
        }
        self.bytes = 0;
        self.clear_spares();
    }
    fn clear_spares(&mut self) {
        for slot in self.slots.values_mut() {
            slot.spare = Vec::new();
        }
        self.spare_bytes = 0;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn frame(id: u64, sequence: u64) -> VideoFrame {
        VideoFrame {
            subscription_id: id,
            sequence,
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 255],
        }
    }
    #[test]
    fn binary_roundtrip_and_bad_lengths_are_rejected_before_body_allocation() {
        let header = frame(8, 2).header().unwrap();
        assert_eq!(decode_header(&header.encode_header()).unwrap(), header);
        for invalid in [
            FrameHeader { len: 9, ..header },
            FrameHeader {
                width: u32::MAX,
                height: u32::MAX,
                ..header
            },
            FrameHeader {
                sequence: 0,
                ..header
            },
            FrameHeader {
                subscription_id: 0,
                ..header
            },
        ] {
            assert!(decode_header(&invalid.encode_header()).is_err());
        }
        let mut bad = header.encode_header();
        bad[6] = 1;
        assert!(decode_header(&bad).is_err());
    }
    #[test]
    fn latest_slot_drops_backlog_and_rejects_stale_and_detached_frames() {
        let mut store = LatestFrames::default();
        assert!(!store.publish(frame(1, 1)));
        assert!(store.activate(1));
        for sequence in 1..=1000 {
            assert!(store.publish(frame(1, sequence)));
        }
        assert_eq!(store.buffered_bytes(), 8);
        assert!(!store.publish(frame(1, 999)));
        let out = store.drain();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].sequence, 1000);
        assert_eq!(store.buffered_bytes(), 0);
        assert!(!store.publish(frame(1, 1000)));
        store.remove(1);
        assert!(!store.publish(frame(1, 1001)));
    }
    #[test]
    fn recycling_reuses_the_allocation_for_consumed_and_superseded_frames() {
        let mut store = LatestFrames::default();
        let key = store.activate_slot(1).unwrap();
        assert_eq!(store.activate_slot(1), Some(key));
        let first = frame(1, 1);
        let first_ptr = first.rgba.as_ptr();
        assert!(store.publish_for_slot(key, first));
        assert!(store.publish_for_slot(key, frame(1, 2)));

        // The producer can reuse a slot's superseded frame even when the
        // consumer lags. The pending frame must keep its own pixels.
        let mut rgba = store.take_buffer(key, 8).unwrap();
        assert_eq!(rgba.as_ptr(), first_ptr);
        rgba.fill(42);
        let (drained_key, latest) = store
            .take_batch()
            .frames
            .into_iter()
            .flatten()
            .next()
            .unwrap();
        assert_eq!(drained_key, key);
        assert_eq!(latest.sequence, 2);
        assert_eq!(latest.rgba, [255, 0, 0, 255, 0, 255, 0, 255]);
        store.recycle_buffer(drained_key, latest.rgba);

        assert!(store.publish_for_slot(
            key,
            VideoFrame {
                subscription_id: 1,
                sequence: 3,
                width: 2,
                height: 1,
                rgba,
            },
        ));
        let (drained_key, latest) = store
            .take_batch()
            .frames
            .into_iter()
            .flatten()
            .next()
            .unwrap();
        assert_eq!(latest.rgba.as_ptr(), first_ptr);
        assert_eq!(latest.rgba, [42; 8]);
        // This slot already has the spare from frame 2. Once used, the
        // consumed storage can be returned for the next frame.
        let previous_spare = store.take_buffer(key, 8).unwrap();
        assert_ne!(previous_spare.as_ptr(), first_ptr);
        store.recycle_buffer(drained_key, latest.rgba);
        let reused = store.take_buffer(key, 8).unwrap();
        assert_eq!(reused.as_ptr(), first_ptr);
    }

    #[test]
    fn reused_subscription_rejects_work_from_a_removed_activation() {
        let mut store = LatestFrames::default();
        let old_key = store.activate_slot(1).unwrap();
        assert!(store.publish_for_slot(old_key, frame(1, 1)));
        let (_, in_flight) = store
            .take_batch()
            .frames
            .into_iter()
            .flatten()
            .next()
            .unwrap();
        store.recycle_buffer(old_key, frame(1, 2).rgba);
        assert_eq!(store.spare_bytes, 8);

        store.remove(1);
        assert_eq!(store.spare_bytes, 0);
        let new_key = store.activate_slot(1).unwrap();
        assert_ne!(old_key, new_key);
        store.recycle_buffer(old_key, in_flight.rgba);
        assert!(store.take_buffer(new_key, 8).is_none());
        assert!(!store.publish_for_slot(old_key, frame(1, 3)));
        assert!(store.publish_for_slot(new_key, frame(1, 4)));

        store.recycle_buffer(new_key, frame(1, 5).rgba);
        store.discard_buffered();
        assert_eq!(store.buffered_bytes(), 0);
        assert_eq!(store.spare_bytes, 0);
        assert_eq!(store.key(1), Some(new_key));
        assert!(!store.publish_for_slot(new_key, frame(1, 4)));
        store.clear();
        assert_ne!(store.activate_slot(1), Some(new_key));
    }

    #[test]
    fn pending_frames_take_priority_over_the_spare_budget() {
        let mut store = LatestFrames::default();
        let full_frame = |id| VideoFrame {
            subscription_id: id,
            sequence: 1,
            width: MAX_WIDTH,
            height: MAX_HEIGHT,
            rgba: vec![0; MAX_FRAME_BYTES],
        };
        let first_key = store.activate_slot(1).unwrap();
        let second_key = store.activate_slot(2).unwrap();
        assert!(store.activate(3));

        let spare = full_frame(1).rgba;
        let spare_ptr = spare.as_ptr();
        store.recycle_buffer(first_key, spare);
        store.recycle_buffer(second_key, full_frame(2).rgba);
        assert_eq!(store.spare_bytes, MAX_FRAME_BYTES);
        let spare = store.take_buffer(first_key, MAX_FRAME_BYTES).unwrap();
        assert_eq!(spare.as_ptr(), spare_ptr);
        store.recycle_buffer(first_key, spare);
        assert!(store.publish(full_frame(2)));
        assert_eq!(store.spare_bytes, MAX_FRAME_BYTES);
        assert!(store.publish(full_frame(3)));
        assert!(store.buffered_bytes() + store.spare_bytes <= MAX_BUFFERED_BYTES);
        assert!(store.take_buffer(first_key, MAX_FRAME_BYTES).is_none());
        assert_eq!(store.take_batch().frames.into_iter().flatten().count(), 2);
    }

    #[test]
    fn stream_count_and_total_raw_memory_are_bounded() {
        let mut store = LatestFrames::default();
        for id in 1..=MAX_STREAMS as u64 {
            assert!(store.activate(id));
        }
        assert!(!store.activate(5));
        for id in 1..=4 {
            let _ = store.publish(VideoFrame {
                subscription_id: id,
                sequence: 1,
                width: MAX_WIDTH,
                height: MAX_HEIGHT,
                rgba: vec![0; MAX_FRAME_BYTES],
            });
        }
        assert!(store.buffered_bytes() <= MAX_BUFFERED_BYTES);
        assert_eq!(store.drain().len(), 2);
        store.clear();
        assert!(store.active_ids().is_empty());
        assert_eq!(store.buffered_bytes(), 0);
    }
}
