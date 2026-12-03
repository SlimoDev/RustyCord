use super::*;

impl NotDiscordUi {
    /// Upload only the newest frame, retaining one GPU texture per active sink.
    pub(super) fn poll_video_frames(&mut self, ctx: &egui::Context) {
        super::voice::prune_expanded_video(ctx, &self.state);
        let Some(shared) = self.video_frames.as_ref() else {
            return;
        };
        let batch = shared
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take_batch();
        self.video_textures
            .retain(|id, _| *id != 0 && batch.active_ids.contains(id));
        if batch.frames.iter().all(Option::is_none) {
            return;
        }
        for (_, frame) in batch.frames.iter().flatten() {
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [frame.width as usize, frame.height as usize],
                &frame.rgba,
            );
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
        let reopened = shared.lock().unwrap().activate_slot(9).unwrap();
        assert!(shared.lock().unwrap().take_buffer(reopened, 8).is_none());
    }
}
