//! GIF providers return both still previews and several independent rendition
//! URLs. A preview/MP4 URL must never be substituted for the GIF/WebP rendition.
use super::*;

pub fn explicit_video(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|url| {
        let video = |format: &str| ["mp4", "webm", "mov", "m4v", "mkv", "avi", "ogv"]
            .iter().any(|kind| format.eq_ignore_ascii_case(kind));
        let format = url.query_pairs().find(|(key, _)| key.eq_ignore_ascii_case("format"));
        format.map_or_else(|| url.path().rsplit_once('.').is_some_and(|(_, format)| video(format)),
            |(_, format)| video(&format))
    })
}

/// Only for a GIF embed's separate video field. A different requested format,
/// a still transformation or a filename supplied in a query is not an MP4.
pub fn gif_video_rendition(value: &str) -> bool {
    trusted_media(value) && url::Url::parse(value).is_ok_and(|url| {
        url.path().rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("mp4"))
            && url.query_pairs().all(|(key, value)| {
                (!key.eq_ignore_ascii_case("format") || value.eq_ignore_ascii_case("mp4"))
                    && (!key.eq_ignore_ascii_case("animated") || value.eq_ignore_ascii_case("true"))
            })
    })
}

pub fn direct_animation(value: &str) -> bool {
    direct_gif(value)
        || animation_rendition(value)
            && url::Url::parse(value).is_ok_and(|url| {
                url.query_pairs().any(|(key, value)| {
                    key.eq_ignore_ascii_case("animated") && value.eq_ignore_ascii_case("true")
                })
            })
}
/// A decodable rendition URL in an explicit animation metadata context. Bare
/// WebP links outside that context remain ordinary images.
pub fn animation_rendition(value: &str) -> bool {
    if direct_gif(value) {
        return true;
    }
    if !trusted_media(value) {
        return false;
    }
    let Ok(url) = url::Url::parse(value) else {
        return false;
    };
    if url.query_pairs().any(|(key, value)| {
        key.eq_ignore_ascii_case("animated") && value.eq_ignore_ascii_case("false")
    }) {
        return false;
    }
    let mut formats = url.query_pairs().filter(|(key, _)| key.eq_ignore_ascii_case("format")).peekable();
    if formats.peek().is_some() {
        return formats.all(|(_, value)| value.eq_ignore_ascii_case("webp"));
    }
    url.path().to_ascii_lowercase().ends_with(".webp")
}
fn animation_url(value: &Value) -> Option<String> {
    let raw = value
        .as_str()
        .or_else(|| value.get("url").and_then(Value::as_str))?;
    let raw = if raw.starts_with("//") {
        format!("https:{raw}")
    } else {
        raw.to_owned()
    }
    .replace("\\/", "/");
    animation_rendition(&raw).then_some(raw)
}
/// Reads only explicitly named animation fields. `preview`, `gifpreview`,
/// `*_still` and video renditions are deliberately not fallback animations.
pub fn provider_animation_source(value: &Value) -> Option<String> {
    provider_animation_sources(value).into_iter().next()
}

/// Keep a short list of distinct downloads, in provider preference order.
/// A proxy can be usable even when the corresponding original returns 403.
pub fn provider_animation_sources(value: &Value) -> Vec<String> {
    let mut choices = Vec::new();
    let mut oversized = None;
    let mut candidate = |media: &Value| {
        if media.is_null() || choices.len() >= 4 {
            return;
        }
        // Tenor provides [width, height], while KLIPY/GIPHY publish named dimensions.
        let too_large = media["dims"].as_array().into_iter().flatten().take(2)
            .chain([&media["width"], &media["height"]])
            .filter_map(|size| size.as_u64().or_else(|| size.as_str()?.parse().ok()))
            .any(|size| size > 1024);
        for source in [media, &media["proxy_url"], &media["webp"]].into_iter().filter_map(animation_url) {
            if too_large {
                oversized.get_or_insert(source);
            } else if !choices.contains(&source) {
                choices.push(source);
                if choices.len() == 4 { break; }
            }
        }
    };
    for field in ["gif_src", "gifSrc"] {
        candidate(&value[field]);
    }
    let legacy = value["media"].as_array().into_iter().flatten().take(8);
    for formats in std::iter::once(&value["media_formats"]).chain(legacy) {
        for field in [
            "gif", "mediumgif", "tinygif", "nanogif",
            "gif_transparent", "tinygif_transparent", "nanogif_transparent",
            "webp", "webp_transparent", "tinywebp_transparent", "nanowebp_transparent",
        ] {
            candidate(&formats[field]);
        }
    }
    // GIPHY includes stills and videos alongside the animated image variants.
    for size in ["fixed_width", "fixed_height", "downsized", "original", "fixed_width_small"] {
        candidate(&value["images"][size]);
    }
    for size in ["hd", "md", "sm", "xs"] {
        for format in ["gif", "webp"] {
            candidate(&value["file"][size][format]);
        }
    }
    for field in ["contentUrl", "src"] {
        candidate(&value[field]);
    }
    if choices.is_empty() {
        choices.extend(oversized);
    }
    choices
}
