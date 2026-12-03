use super::*;
use notdiscord_core::video::{SlotKey, VideoFrame};
use std::sync::Arc;

/// At most ONE UI-owned upload allocation across all subscriptions. egui holds
/// an Arc until the texture delta is consumed. Never update an in-flight image.
pub(super) struct Upload {
    id: u64,
    key: SlotKey,
    updated: Instant,
    image: Arc<egui::ColorImage>,
}

fn convert(pixels: &mut Vec<egui::Color32>, rgba: &[u8]) {
    let (samples, remainder) = rgba.as_chunks::<4>();
    debug_assert!(remainder.is_empty());
    pixels.clear();
    for block in samples.chunks(128) {
        // Each opaque block can be copied without a per-pixel branch or alpha
        // conversion. Check EVERY alpha, including the final short block.
        if block[0][3] == 255 && block.iter().fold(255, |mask, p| mask & p[3]) == 255 {
            pixels.extend(
                block
                    .iter()
                    .map(|p| egui::Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])),
            );
        } else {
            pixels.extend(
                block
                    .iter()
                    .map(|p| egui::Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3])),
            );
        }
    }
}

fn prepare_upload(saved: &mut Option<Upload>, key: SlotKey, frame: &VideoFrame) -> egui::ImageData {
    // LatestFrames validated canvas and payload before admitting the frame.
    let size = [frame.width as usize, frame.height as usize];
    if let Some(previous) = saved.as_mut() {
        if previous.image.size == size {
            if let Some(image) = Arc::get_mut(&mut previous.image) {
                convert(&mut image.pixels, &frame.rgba);
                previous.key = key;
                previous.id = frame.subscription_id;
                previous.updated = Instant::now();
                return egui::ImageData::Color(previous.image.clone());
            }
        }
        if key == previous.key || previous.image.pixels.len() < size[0] * size[1] {
            // Drop our hold before allocating on resize or replacing a busy slot.
            *saved = None;
        }
    }
    let mut pixels = Vec::with_capacity(size[0] * size[1]);
    convert(&mut pixels, &frame.rgba);
    let image = Arc::new(egui::ColorImage::new(size, pixels));
    if saved.is_none() {
        *saved = Some(Upload {
            id: frame.subscription_id,
            key,
            updated: Instant::now(),
            image: image.clone(),
        });
    }
    egui::ImageData::Color(image)
}

impl NotDiscordUi {
    /// Upload only the newest frame, retaining one GPU texture per active sink.
    pub(super) fn poll_video_frames(&mut self, ctx: &egui::Context) {
        super::voice::prune_expanded_video(ctx, &self.state);
        let Some(shared) = self.video_frames.as_ref() else {
            return;
        };
        let (batch, expired) = {
            let mut store = shared.lock().unwrap_or_else(|error| error.into_inner());
            let expired = self.video_upload.as_ref().is_some_and(|u| {
                store.key(u.id) != Some(u.key) || u.updated.elapsed() >= Duration::from_secs(2)
            });
            (store.take_batch(), expired)
        };
        if expired {
            self.video_upload = None;
        }
        self.video_textures
            .retain(|id, _| *id != 0 && batch.active_ids.contains(id));
        if batch.frames.iter().all(Option::is_none) {
            return;
        }
        for (key, frame) in batch.frames.iter().flatten() {
            let image = prepare_upload(&mut self.video_upload, *key, frame);
            if let Some(texture) = self.video_textures.get_mut(&frame.subscription_id) {
                texture.set(image, egui::TextureOptions::LINEAR);
            } else {
                let texture = ctx.load_texture(
                    format!("call-video:{}", frame.subscription_id),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.video_textures.insert(frame.subscription_id, texture);
            }
        }
        let mut store = shared.lock().unwrap_or_else(|error| error.into_inner());
        for (key, frame) in batch.frames.into_iter().flatten() {
            store.recycle_buffer(key, frame.rgba);
        }
    }
    pub(super) fn video_texture(
        &self,
        id: u64,
        _ctx: &egui::Context,
    ) -> Option<egui::TextureHandle> {
        self.video_textures.get(&id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::egui;
    use notdiscord_core::video::*;

    #[test]
    fn opaque_and_mixed_blocks_match_egui_including_partial_blocks() {
        let mut dest = Vec::new();
        for count in [1, 127, 128, 129, 511, 1027] {
            let rgba: Vec<_> = (0..count)
                .flat_map(|i| {
                    [
                        i as u8,
                        (i * 13) as u8,
                        (i * 7) as u8,
                        if i < 256 {
                            i as u8
                        } else if i % 389 == 0 {
                            0
                        } else {
                            255
                        },
                    ]
                })
                .collect();
            super::convert(&mut dest, &rgba);
            assert_eq!(
                dest,
                egui::ColorImage::from_rgba_unmultiplied([count, 1], &rgba).pixels
            );
        }
    }

    #[test]
    fn upload_waits_for_the_last_reader_and_discards_expired_storage() {
        let (mut app, _, _) = super::super::tests::harness();
        let shared = SharedVideoFrames::default();
        app.video_frames = Some(shared.clone());
        let ctx = app.ctx.clone();
        let key = shared.lock().unwrap().activate_slot(9).unwrap();
        let publish = |sequence: u64| {
            assert!(shared.lock().unwrap().publish_for_slot(
                key,
                VideoFrame {
                    subscription_id: 9,
                    sequence,
                    width: 1,
                    height: 1,
                    rgba: vec![sequence as u8, 4, 5, 255],
                }
            ))
        };
        publish(1);
        app.poll_video_frames(&ctx);
        let first = app.video_upload.as_ref().unwrap().image.clone();
        publish(2);
        app.poll_video_frames(&ctx);
        let ptr = app.video_upload.as_ref().unwrap().image.pixels.as_ptr();
        assert_ne!(ptr, first.pixels.as_ptr());
        drop(ctx.tex_manager().write().take_delta());
        publish(3);
        app.poll_video_frames(&ctx);
        let saved = app.video_upload.as_ref().unwrap();
        assert_eq!(saved.image.pixels.as_ptr(), ptr);
        assert_eq!(saved.image.pixels[0].r(), 3);
        assert_eq!(first.pixels[0].r(), 1);
        app.video_upload.as_mut().unwrap().updated -= std::time::Duration::from_secs(3);
        app.poll_video_frames(&ctx);
        assert!(app.video_upload.is_none());
        assert!(app.video_textures.contains_key(&9)); // retain the visible still frame
        publish(4);
        app.poll_video_frames(&ctx);
        assert!(app.video_upload.is_some());
        app.pictures.set_visual_suspended(true);
        app.process_updates(&ctx);
        assert!(app.video_upload.is_none() && app.video_textures.is_empty());
    }

    #[test]
    #[ignore = "offline conversion benchmark, run separately for each mode"]
    fn video_upload_bench() {
        use std::{hint::black_box, time::Instant};
        let baseline = std::env::var("ND_VIDEO_BASE").as_deref() == Ok("1");
        let mut frames = LatestFrames::default();
        let key = frames.activate_slot(7).unwrap();
        let mut frame = VideoFrame {
            subscription_id: 7,
            sequence: 1,
            width: 1280,
            height: 720,
            rgba: vec![255; 1280 * 720 * 4],
        };
        let mut sampler = crate::performance_process::ProcessSampler::default();
        for mixed in [false, true] {
            for (i, p) in frame.rgba.chunks_exact_mut(4).enumerate() {
                p[0] = (i % 131) as u8;
                p[3] = if mixed && i % 877 == 0 { 128 } else { 255 };
            }
            let mut saved = None;
            let mut ms = Vec::with_capacity(240);
            let mut active = 0;
            for i in 0..252 {
                frame.rgba[0] = i as u8;
                let start = Instant::now();
                let image: egui::ImageData = if baseline {
                    egui::ColorImage::from_rgba_unmultiplied([1280, 720], black_box(&frame.rgba))
                        .into()
                } else {
                    super::prepare_upload(&mut saved, key, black_box(&frame))
                };
                let egui::ImageData::Color(ref pixels) = image;
                black_box(&pixels.pixels);
                let time = start.elapsed().as_secs_f64() * 1000.;
                if i >= 12 {
                    ms.push(time);
                    if i % 12 == 0 {
                        active =
                            active.max(sampler.sample().client.private_working_set_bytes.unwrap());
                    }
                }
                drop(image);
            }
            let between = sampler.sample().client.private_working_set_bytes.unwrap();
            drop(saved);
            let released = sampler.sample().client.private_working_set_bytes.unwrap();
            ms.sort_by(f64::total_cmp);
            println!(
                "ND_VIDEO {}",
                serde_json::json!({"baseline":baseline,"mixed":mixed,
                "mean_ms":ms.iter().sum::<f64>()/ms.len() as f64,"p95_ms":ms[227],
                "active_max_bytes":active,"between_bytes":between,"released_bytes":released})
            );
        }
    }

    #[test]
    fn rgba_frames_reuse_buffer_and_texture_and_detach_frees_both() {
        let (mut app, _, _) = super::super::tests::harness();
        let shared = SharedVideoFrames::default();
        app.video_frames = Some(shared.clone());
        let key = shared.lock().unwrap().activate_slot(9).unwrap();
        let initial_rgba = vec![255, 0, 0, 255, 0, 255, 0, 128];
        let allocation = initial_rgba.as_ptr();
        let frame = |sequence, rgba| VideoFrame {
            subscription_id: 9,
            sequence,
            width: 2,
            height: 1,
            rgba,
        };
        assert!(shared.lock().unwrap().publish(frame(1, initial_rgba)));
        let ctx = app.ctx.clone();
        app.poll_video_frames(&ctx);
        let first = app.video_textures[&9].id();

        let mut rgba = shared.lock().unwrap().take_buffer(key, 8).unwrap();
        assert_eq!(rgba.as_ptr(), allocation);
        rgba.copy_from_slice(&[0, 0, 255, 255, 128, 96, 64, 127]);
        assert!(shared.lock().unwrap().publish(frame(2, rgba)));
        app.poll_video_frames(&ctx);
        assert_eq!(first, app.video_textures[&9].id());
        assert_eq!(app.video_textures.len(), 1);
        assert_eq!(shared.lock().unwrap().buffered_bytes(), 0);

        let textures_delta = ctx.tex_manager().write().take_delta();
        let uploaded = textures_delta
            .set
            .iter()
            .rev()
            .find(|(id, _)| *id == first)
            .map(|(_, delta)| delta)
            .unwrap();
        assert_eq!(uploaded.options, egui::TextureOptions::LINEAR);
        let egui::ImageData::Color(image) = &uploaded.image;
        assert_eq!(image.size, [2, 1]);
        assert_eq!(
            image.pixels,
            [
                egui::Color32::BLUE,
                egui::Color32::from_rgba_unmultiplied(128, 96, 64, 127),
            ],
        );

        shared.lock().unwrap().remove(9);
        app.poll_video_frames(&ctx);
        assert!(app.video_textures.is_empty());
        assert!(app.video_upload.is_none());
        let reopened = shared.lock().unwrap().activate_slot(9).unwrap();
        assert!(shared.lock().unwrap().take_buffer(reopened, 8).is_none());
    }
}
