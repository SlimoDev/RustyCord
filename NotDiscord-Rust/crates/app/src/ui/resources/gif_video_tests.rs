use super::*;
use std::{cell::Cell, time::Instant};

// Synthetic silent H.264 baseline at 30 fps. A yellow square moves from left
// to right against a navy background throughout the clip.
const HD: &[u8] = include_bytes!("motion_hd_test.mp4");
const LONG: &[u8] = include_bytes!("motion_long_test.mp4");

fn check_clip(bytes: &[u8], canvas: (u32, u32), seconds: u64, surface: GifSurface) {
    let started = Instant::now();
    let decoded = decode(bytes, surface, || false).unwrap();
    let elapsed = started.elapsed();
    let frames = &decoded.frames;
    let output_bytes: usize = frames.iter().map(|f| f.2.len()).sum();
    let duration: Duration = frames.iter().map(|f| f.3).sum();
    eprintln!(
        "MP4 {canvas:?} {surface:?} retained={} rgba_bytes={output_bytes} duration={duration:?} decode={elapsed:?}",
        frames.len()
    );
    assert_eq!(decoded.canvas, canvas);
    assert!((2..=400).contains(&frames.len()));
    let mib = if surface == GifSurface::PickerHover {
        2
    } else {
        8
    };
    assert!(output_bytes <= mib * 1024 * 1024);
    assert!(duration.abs_diff(Duration::from_secs(seconds)) <= Duration::from_millis(20));
    for (w, h, pixels, delay) in frames {
        assert!(*w > 0 && *h > 0 && !delay.is_zero());
        assert_eq!(pixels.len(), *w as usize * *h as usize * 4);
    }
    assert_ne!(frames[0].2, frames.last().unwrap().2);
    // The synthetic clip has a navy background and a bright yellow block.
    // Wrong chroma offsets can produce changing but visibly broken frames.
    let pixels = &frames[frames.len() / 2].2;
    assert!(
        pixels
            .chunks_exact(4)
            .any(|p| p[0] > 180 && p[1] > 180 && p[2] < 90)
    );
    assert!(
        pixels
            .chunks_exact(4)
            .any(|p| p[0] < 60 && p[1] < 60 && p[2] > 80)
    );
}

#[test]
fn source_limits_and_retained_memory_are_independent() {
    for (canvas, count) in [
        ((1920, 1080), 600),
        ((720, 1280), 450),
        ((640, 360), 1800),
        ((480, 360), 401),
    ] {
        for surface in [
            GifSurface::Chat,
            GifSurface::Viewer,
            GifSurface::Picker,
            GifSurface::PickerHover,
        ] {
            let plan = plan(surface, canvas, count).unwrap();
            let bytes = plan.target.0 as usize * plan.target.1 as usize * 4 * plan.retained;
            let mib = if surface == GifSurface::PickerHover {
                2
            } else {
                8
            };
            assert!(bytes <= mib * 1024 * 1024);
            assert_eq!(plan.retained, (0..count).step_by(plan.step).count());
        }
    }
    let failure = |size, n| plan(GifSurface::Chat, size, n).err().unwrap();
    assert_eq!(failure((0, 480), 10), BAD);
    assert_eq!(failure((3840, 2160), 10), TOO_WIDE);
    assert_eq!(failure((1920, 1080), 1800), TOO_MUCH_WORK);
    assert_eq!(failure((640, 360), 1801), TOO_LONG);
    assert_eq!(failure((640, 360), 1), STILL);
}

#[test]
fn padded_surfaces_preserve_visible_rows_and_require_complete_chroma() {
    assert!(aligned(360, 368));
    assert!(!aligned(360, 384));
    assert!(!aligned(360, 352));
    let raw = [16, 235, 16, 235, 0, 0, 0, 0, 128, 128];
    let pixels = nv12(&raw, 2, 4, (2, 2), (2, 2), false, false).unwrap();
    assert_eq!(pixels, [0, 0, 0, 255, 255, 255, 255, 255].repeat(2));
    assert!(nv12(&raw[..9], 2, 4, (2, 2), (2, 2), false, false).is_err());
    assert!(nv12(&raw, usize::MAX, 4, (2, 2), (2, 2), false, false).is_err());
    assert_eq!(
        rgba(&[9, 9, 9, 9, 1, 2, 3, 0], -4, 2, (1, 1), (1, 1)).unwrap(),
        [3, 2, 1, 255]
    );
}

#[test]
fn hd_gif_preserves_motion_and_timing_above_old_dimension_and_pixel_limits() {
    assert_eq!(video_samples(HD), Some(90));
    if api().is_err() {
        return; // Windows Media Feature Pack is optional.
    }
    check_clip(HD, (1280, 720), 3, GifSurface::Chat);
    check_clip(HD, (1280, 720), 3, GifSurface::Viewer);
}

#[test]
fn long_gif_keeps_the_whole_timeline_under_budget_and_can_be_cancelled() {
    assert_eq!(video_samples(LONG), Some(450));
    if api().is_err() {
        return;
    }
    check_clip(LONG, (480, 360), 15, GifSurface::Chat);
    check_clip(LONG, (480, 360), 15, GifSurface::PickerHover);
    let checks = Cell::new(0);
    let result = decode(LONG, GifSurface::Chat, || {
        checks.set(checks.get() + 1);
        checks.get() >= 12
    });
    assert_eq!(result.unwrap_err(), CANCELLED);
}
