//! One playback request. Try explicit media first; the HTML page may refuse
//! access even when Discord supplied several usable CDN renditions.
use super::*;
use crate::ui::media_limit;
use std::io::Read;

const MAX_ATTEMPTS: usize = 7;
const CANCELLED: &str = "Carga del GIF cancelada.";
const STILL: &str = "El proveedor solo entregó una imagen fija. Puedes abrir el original.";

enum Failure {
    Next(String),
    Stop(String),
}

fn candidates(key: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut add = |value: &str| {
        if !urls.iter().any(|u| u == value)
            && allowed(value)
            && (animation_rendition(value)
                || gif_video_rendition(value)
                || value == key && opaque_discord_attachment(value))
        {
            urls.push(value.to_owned());
        }
    };
    let entries = cache().entries.lock().unwrap_or_else(|e| e.into_inner());
    let entry = entries.get(key);
    if let Some(preferred) = entry.and_then(|e| e.preferred.as_deref()) {
        add(preferred);
    }
    if !gif_page(key) && !gif_video_rendition(key) {
        add(key);
    }
    if let Some(entry) = entry {
        if let Some(url) = &entry.sources.animation {
            add(url);
        }
        for url in entry.advertised.iter().chain(&entry.sources.extra) {
            add(url);
        }
        if let Some(url) = &entry.sources.poster {
            add(url);
        }
    }
    urls
}

fn try_sources(
    key: &str,
    cancelled: &impl Fn() -> bool,
    mut fetch: impl FnMut(&str) -> Result<DecodedAnimation, Failure>,
    read_metadata: impl FnOnce() -> Result<String, String>,
) -> Result<DecodedAnimation, String> {
    let mut attempted = HashSet::new();
    let mut reason = None;
    let mut urls = candidates(key);
    let mut metadata = Some(read_metadata);
    loop {
        for url in urls {
            if cancelled() {
                return Err(CANCELLED.into());
            }
            // A full catalog of expired URLs must still leave one attempt
            // for a replacement that is declared by the provider page.
            let reserve = usize::from(gif_page(key) && metadata.is_some());
            if attempted.len() >= MAX_ATTEMPTS - reserve {
                break;
            }
            if !attempted.insert(url.clone()) {
                continue;
            }
            let result = fetch(&url);
            if cancelled() {
                return Err(CANCELLED.into());
            }
            match result {
                Ok(animation) if animation.frames.len() > 1 => {
                    let mut entries = cache().entries.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(entry) = entries.get_mut(key) {
                        entry.preferred = Some(url);
                        entry.checked = Some(Instant::now());
                    }
                    return Ok(animation);
                }
                Ok(_) => {
                    reason.get_or_insert_with(|| STILL.to_owned());
                }
                Err(Failure::Stop(error)) => return Err(error),
                Err(Failure::Next(error)) => {
                    if reason.as_deref().is_none_or(|s| s == STILL) {
                        reason = Some(error);
                    }
                }
            }
        }
        if cancelled() {
            return Err(CANCELLED.into());
        }
        if !gif_page(key) || attempted.len() == MAX_ATTEMPTS {
            break;
        }
        let Some(read) = metadata.take() else { break };
        // One fresh lookup per explicit request, coalesced by resolve(). Keep
        // the advertised alternatives so retry never depends on HTML access.
        for url in &attempted {
            invalidate(key, url, reason.as_deref().unwrap_or(STILL));
        }
        retry(key);
        let result = read();
        urls = candidates(key);
        match result {
            Ok(url) if allowed(&url) && animation_rendition(&url) => urls.insert(0, url),
            Err(error) if reason.is_none() || reason.as_deref() == Some(STILL) => {
                reason = Some(error)
            }
            _ => {}
        }
    }
    Err(reason.unwrap_or_else(|| "No hay una animación compatible disponible.".into()))
}

fn status_error(status: reqwest::StatusCode) -> Option<Failure> {
    provider_error(status).map(|message| match status.as_u16() {
        401 | 403 | 404 | 410 | 415 | 500..=599 => Failure::Next(message),
        _ => Failure::Stop(message),
    })
}

pub(in crate::ui::resources) fn play(
    key: &str,
    surface: GifSurface,
    limit: u64,
    cancelled: impl Fn() -> bool,
) -> Result<DecodedAnimation, String> {
    let mut remaining = limit;
    try_sources(
        key,
        &cancelled,
        |url| {
            if remaining == 0 {
                return Err(Failure::Stop(media_limit::error(limit)));
            }
            let response = follow(url, &cancelled).map_err(Failure::Stop)?;
            if let Some(failure) = status_error(response.status()) {
                return Err(failure);
            }
            let video = gif_video_rendition(url);
            let max = if video {
                remaining.min(gif_video::MAX_BYTES as u64)
            } else {
                remaining
            };
            let length = response.content_length();
            if length.is_some_and(|n| n > max) {
                return Err(Failure::Next(media_limit::error(max)));
            }
            let mut reader = response.take(max + 1);
            let decoded = if video {
                let data = response_bytes_cancellable(&mut reader, length, max, &cancelled)
                    .map_err(Failure::Stop)?;
                gif_video::decode(&data, surface, &cancelled)
            } else {
                let body = gif_body::AnimationBody::read(
                    &mut reader,
                    length,
                    max,
                    Some(&std::env::temp_dir()),
                    &cancelled,
                )
                .map_err(Failure::Stop)?;
                body.decode(surface, &cancelled)
            };
            remaining = remaining.saturating_sub(max + 1 - reader.limit());
            decoded.map_err(Failure::Next)
        },
        || resolve(key, Want::Animation, &cancelled),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::StatusCode;

    fn page() -> String {
        format!("https://klipy.com/gifs/demo-{}", uuid::Uuid::new_v4())
    }
    fn frames(n: usize) -> DecodedAnimation {
        let mut bytes = Vec::new();
        {
            let mut encoder =
                gif::Encoder::new(&mut bytes, 1, 1, &[0, 0, 0, 255, 255, 255]).unwrap();
            for i in 0..n {
                let frame = gif::Frame {
                    width: 1,
                    height: 1,
                    delay: 10,
                    buffer: std::borrow::Cow::Owned(vec![(i % 2) as u8]),
                    ..Default::default()
                };
                encoder.write_frame(&frame).unwrap();
            }
        }
        decode_animation_for(&bytes, GifSurface::Chat, || false).unwrap()
    }

    #[test]
    fn forbidden_original_uses_proxy_without_html_and_remembers_success_for_viewer() {
        let page = page();
        let direct = "https://media.tenor.com/example.gif";
        let proxy =
            "https://images-ext-2.discordapp.net/external/test/https/media.tenor.com/example.gif";
        for key in [&*page, direct] {
            remember_variants(key, direct, &[direct.into(), proxy.into()], &[], "");
            let mut requests = vec![];
            let result = try_sources(
                key,
                &|| false,
                |url| {
                    requests.push(url.to_owned());
                    if url == direct {
                        return Err(status_error(StatusCode::FORBIDDEN).unwrap());
                    }
                    Ok(frames(2))
                },
                || panic!("Must not hit the provider page"),
            )
            .unwrap();
            assert_eq!(result.frames.len(), 2);
            assert_eq!(requests, [direct, proxy]);
            assert_eq!(known_animation(key).as_deref(), Some(proxy));
            remember_variants(key, "", &[], &[], "https://media.tenor.com/fixed.gif");
            assert_eq!(candidates(key)[0], proxy);
        }
    }

    #[test]
    fn seven_expired_variants_still_leave_one_slot_for_fresh_page_media() {
        let page = page();
        let urls: Vec<_> = (0..7).map(|i| format!("https://static.klipy.com/stale-{i}.gif")).collect();
        let videos = ["https://static.klipy.com/v1.mp4".into(), "https://static.klipy.com/v2.mp4".into()];
        remember_variants(&page, &urls[0], &urls[1..4], &videos, &urls[6]);
        let mut calls = vec![];
        let updated = "https://static.klipy.com/current.gif";
        let result = try_sources(&page, &|| false, |url| {
            calls.push(url.to_owned());
            if url == updated { Ok(frames(2)) } else { Err(status_error(StatusCode::NOT_FOUND).unwrap()) }
        }, || Ok(updated.into())).unwrap();
        assert_eq!(result.frames.len(), 2);
        assert_eq!(calls.len(), MAX_ATTEMPTS);
        assert_eq!(calls.last().unwrap(), updated);
        assert_eq!(known_animation(&page).as_deref(), Some(updated));
    }

    #[test]
    fn blocked_html_does_not_poison_a_later_retry_with_same_direct_source() {
        let page = page();
        let url = "https://static.klipy.com/item.gif";
        remember_source(&page, url);
        let mut requests = 0;
        let error = try_sources(
            &page,
            &|| false,
            |_| {
                requests += 1;
                Err(status_error(StatusCode::FORBIDDEN).unwrap())
            },
            || Err(provider_error(StatusCode::FORBIDDEN).unwrap()),
        )
        .unwrap_err();
        assert!(error.contains("403"));
        assert_eq!(requests, 1);
        retry(&page);
        let decoded = try_sources(
            &page,
            &|| false,
            |s| {
                assert_eq!(s, url);
                Ok(frames(2))
            },
            || panic!("Retry must retain the declared media URL"),
        )
        .unwrap();
        assert_eq!(decoded.frames.len(), 2);
    }

    #[test]
    fn still_preview_never_counts_as_motion_and_neither_cancellation_nor_429_fans_out() {
        let page = page();
        let still = "https://static.klipy.com/poster.gif";
        remember_variants(&page, "", &["https://bad.invalid/a.gif".into()], &[], still);
        assert_eq!(candidates(&page), [still]);
        assert!(
            try_sources(
                &page,
                &|| false,
                |_| Ok(frames(1)),
                || Err("HTTP 403".into())
            )
            .is_err()
        );
        assert!(known_animation(&page).is_none());
        remember_variants(&page, "https://static.klipy.com/main.gif", &[], &[], still);
        let cancelled = std::cell::Cell::new(false);
        let error = try_sources(
            &page,
            &|| cancelled.get(),
            |_| {
                cancelled.set(true);
                Ok(frames(2))
            },
            || panic!(),
        )
        .unwrap_err();
        assert_eq!(error, CANCELLED);
        let mut calls = 0;
        let error = try_sources(
            &page,
            &|| false,
            |_| {
                calls += 1;
                Err(status_error(StatusCode::TOO_MANY_REQUESTS).unwrap())
            },
            || panic!(),
        )
        .unwrap_err();
        assert!(error.contains("429"));
        assert_eq!(calls, 1);
    }

    #[test]
    fn gifv_prefers_declared_video_over_unavailable_provider_page() {
        let page = page();
        let video = "https://media.tenor.com/sample.mp4";
        let items = notdiscord_core::parsing::embeds(&serde_json::json!([{
            "url":page, "type":"gifv", "thumbnail":{"url":"https://media.tenor.com/still.png"},
            "video":{"url":video}
        }]));
        let item = &items[0];
        remember_variants(
            &item.url,
            "",
            &[],
            &item.animation_videos,
            item.preview_url.as_deref().unwrap(),
        );
        assert_eq!(candidates(&page), [video]);
        assert_eq!(known_animation(&page), None);
        assert!(gif_video_rendition(video));
        assert!(candidates(video).is_empty(), "Direct videos are not GIF embeds");
    }
}
