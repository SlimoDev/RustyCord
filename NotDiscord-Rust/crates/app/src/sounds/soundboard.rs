//! One latest-only local output for soundboard effects. Decoding, downmixing
//! and the Windows playback clock run outside both the UI and the voice actor.
use super::{Clip, FILE_LIMIT, clip_output::NativeClip, import, prepare_clip};
use std::{
    collections::VecDeque,
    sync::{Arc, atomic::{AtomicU64, Ordering}},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use windows::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::WaitForSingleObject,
};

const PCM_LIMIT: usize = 2 * 1024 * 1024;
const CLIP_LIMIT: usize = 16;

enum Source {
    Cached(Arc<Clip>),
    Downloaded(Vec<u8>),
}

#[derive(Default)]
struct Bank {
    clips: VecDeque<(u64, Arc<Clip>)>,
    http: Option<reqwest::Client>,
    last_request: Option<Instant>,
}

impl Bank {
    fn cached(&mut self, id: u64) -> Option<Arc<Clip>> {
        let index = self.clips.iter().position(|(key, _)| *key == id)?;
        let entry = self.clips.remove(index)?;
        let clip = entry.1.clone();
        self.clips.push_back(entry);
        Some(clip)
    }

    fn store(&mut self, id: u64, clip: Arc<Clip>) {
        if clip.bytes() > PCM_LIMIT {
            return;
        }
        let mut used: usize = self.clips.iter().map(|(_, clip)| clip.bytes()).sum();
        while used + clip.bytes() > PCM_LIMIT || self.clips.len() >= CLIP_LIMIT {
            if let Some((_, old)) = self.clips.pop_front() {
                used -= old.bytes();
            }
        }
        self.clips.push_back((id, clip));
    }

    async fn download(&mut self, id: u64) -> Result<Vec<u8>, String> {
        if let Some(last) = self.last_request {
            tokio::time::sleep(Duration::from_millis(200).saturating_sub(last.elapsed())).await;
        }
        if self.http.is_none() {
            self.http = Some(reqwest::Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(6))
                .pool_idle_timeout(Duration::from_secs(30))
                .build().map_err(|_| "No se pudo preparar la descarga del sonido.")?);
        }
        if !crate::ui::cdn_ready() {
            return Err("Discord pidió esperar antes de descargar más sonidos.".into());
        }
        self.last_request = Some(Instant::now());
        // A numeric ID on one fixed origin. Never pass the API client, token
        // or any URL supplied by a gateway event to this request.
        let mut response = self.http.as_ref().unwrap()
            .get(format!("https://cdn.discordapp.com/soundboard-sounds/{id}"))
            .send().await.map_err(|_| "No se pudo descargar el sonido.")?;
        if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            crate::ui::cdn_rate_limited(response.headers());
            return Err("Discord pidió esperar antes de descargar más sonidos.".into());
        }
        if response.status() != reqwest::StatusCode::OK {
            return Err(format!("El sonido no está disponible (HTTP {}).", response.status().as_u16()));
        }
        let too_large = "El sonido supera el límite de descarga.";
        if response.content_length().is_some_and(|n| n > FILE_LIMIT) {
            return Err(too_large.into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "Descarga de sonido incompleta.")? {
            if chunk.len() > FILE_LIMIT as usize - bytes.len() {
                return Err(too_large.into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

#[derive(Default)]
pub(crate) struct SoundboardPlayer {
    bank: Arc<Mutex<Bank>>,
    epoch: Arc<AtomicU64>,
    cancel: CancellationToken,
}

impl Drop for SoundboardPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

impl SoundboardPlayer {
    pub(crate) fn stop(&mut self) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        self.cancel.cancel();
    }

    pub(crate) fn play(
        &mut self,
        id: &str,
        volume: f32,
    ) -> impl Future<Output = Result<(), String>> + Send + 'static + use<> {
        self.stop();
        self.cancel = CancellationToken::new();
        let cancel = self.cancel.clone();
        let guard = cancel.clone().drop_guard();
        let epoch = self.epoch.clone();
        let expected = epoch.load(Ordering::Acquire);
        let bank = self.bank.clone();
        let id = id.parse::<u64>().ok().filter(|&n| n != 0 && n.to_string() == id);
        async move {
            let _guard = guard;
            let id = id.ok_or("El identificador del sonido no es válido.")?;
            if !(0.0..=1.0).contains(&volume) {
                return Err("El volumen del sonido no es válido.".into());
            }
            if volume == 0.0 {
                return Ok(());
            }
            let token = cancel.clone();
            let play = async move {
                // The worker retains this permit through NativeClip::drop.
                // Aborting its future cannot start a second decoder or device.
                let mut bank = bank.lock_owned().await;
                let source = match bank.cached(id) {
                    Some(clip) => Source::Cached(clip),
                    None => Source::Downloaded(bank.download(id).await?),
                };
                tokio::task::spawn_blocking(move || {
                    if token.is_cancelled() {
                        return Ok(());
                    }
                    let clip = match source {
                        Source::Cached(clip) => clip,
                        Source::Downloaded(bytes) => {
                            let clip = Arc::new(import::decode_soundboard(bytes, &token)?);
                            bank.store(id, clip.clone());
                            clip
                        }
                    };
                    let samples = prepare_clip(clip, volume, false)?;
                    if token.is_cancelled() {
                        return Ok(());
                    }
                    let Some(output) = NativeClip::new(samples, false, &epoch, expected)? else {
                        return Ok(());
                    };
                    let wake = output.wake().ok_or("No se pudo supervisar la salida de audio.")?;
                    let started = Instant::now();
                    while !token.is_cancelled() && !output.finished() {
                        if started.elapsed() > Duration::from_secs(7) {
                            return Err("La salida del sonido no respondió a tiempo.".into());
                        }
                        // NativeClip owns the event until output is dropped.
                        match unsafe { WaitForSingleObject(wake, 20) } {
                            WAIT_OBJECT_0 | WAIT_TIMEOUT => {}
                            _ => return Err("Falló la salida de audio del panel.".into()),
                        }
                    }
                    Ok(())
                }).await.map_err(|_| "No se pudo preparar el sonido del panel.")?
            };
            tokio::select! {
                biased;
                _ = cancel.cancelled() => Ok(()),
                result = play => result,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_mp3_and_ogg_are_bounded_mono_and_reuse_unscaled_pcm() {
        for bytes in [
            &include_bytes!("../../tests/fixtures/audio/synthetic-0.25s.mp3")[..],
            &include_bytes!("../../tests/fixtures/audio/synthetic-0.25s.ogg")[..],
        ] {
            let clip = Arc::new(import::decode_soundboard(bytes.to_vec(), &CancellationToken::new()).unwrap());
            assert!((10000..=15000).contains(&clip.frames()));
            let full = prepare_clip(clip.clone(), 1.0, false).unwrap();
            let half = prepare_clip(clip, 0.5, false).unwrap();
            assert!(full.iter().any(|&v| v != 0));
            assert!(full.iter().zip(half.iter()).all(|(&a, &b)| a / 2 == b));
        }
    }

    #[test]
    fn rejects_long_corrupt_and_oversize_clips_before_output() {
        for bytes in [
            include_bytes!("../../tests/fixtures/audio/synthetic-60s.ogg").to_vec(),
            include_bytes!("../../tests/fixtures/audio/synthetic-60s.mp3").to_vec(),
            b"OggS".to_vec(),
            vec![0; FILE_LIMIT as usize + 1],
        ] {
            assert!(import::decode_soundboard(bytes, &CancellationToken::new()).is_err());
        }
    }

    #[test]
    fn cache_evicts_least_recently_used_by_weight_and_count() {
        let mut bank = Bank::default();
        let clip = |frames| Arc::new(Clip { samples: vec![0; frames].into(), stream: None });
        for id in 1..=4 {
            bank.store(id, clip(240_000));
        }
        assert!(bank.cached(1).is_some());
        bank.store(5, clip(240_000));
        assert!(bank.cached(2).is_none() && bank.cached(1).is_some());
        for id in 6..=30 {
            bank.store(id, clip(1));
        }
        assert_eq!(bank.clips.len(), CLIP_LIMIT);
    }

    #[tokio::test]
    async fn invalid_muted_stopped_and_replaced_sounds_never_request_audio() {
        let mut player = SoundboardPlayer::default();
        for id in ["", "0", "01", "1/2", "+1", "2?token=x", "18446744073709551616"] {
            assert!(player.play(id, 1.0).await.is_err());
        }
        assert!(player.play("1", f32::NAN).await.is_err());
        player.play("1", 0.0).await.unwrap();
        let first = player.play("1", 1.0);
        let second = player.play("2", 0.5);
        player.stop();
        first.await.unwrap();
        second.await.unwrap();
        assert!(player.bank.lock().await.http.is_none());
    }
}
