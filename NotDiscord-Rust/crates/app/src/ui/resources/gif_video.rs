//! Silent playback of self-contained MP4 renditions from GIF embeds.
//! The worker hands Media Foundation bytes only. No URL, filename or player.
use super::{DecodedAnimation, GifSurface};
use std::{ffi::c_void, sync::OnceLock, time::Duration};
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        },
        UI::Shell::SHCreateMemStream,
    },
    core::{HRESULT, Interface, PCSTR, w},
};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const BAD: &str = "El MP4 del GIF no es compatible con el decodificador de Windows.";
const LIMIT: &str = "El vídeo del GIF supera el presupuesto local de animación.";
const CANCELLED: &str = "Carga del GIF cancelada.";
const MAX_BYTES: usize = 25 * 1024 * 1024;

// Load optional OS components only on first MP4. A Windows N installation
// without the Media Feature Pack must still be able to launch the client.
type Raw = *mut c_void;
type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Stop = unsafe extern "system" fn() -> HRESULT;
type Stream = unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT;
type Reader = unsafe extern "system" fn(Raw, Raw, *mut Raw) -> HRESULT;
type Attributes = unsafe extern "system" fn(*mut Raw, u32) -> HRESULT;
type MediaType = unsafe extern "system" fn(*mut Raw) -> HRESULT;
struct Api {
    start: Start,
    stop: Stop,
    stream: Stream,
    reader: Reader,
    attributes: Attributes,
    media_type: MediaType,
}
fn api() -> Result<&'static Api, &'static str> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    // Modules remain loaded for the lifetime of the cached function pointers.
    API.get_or_init(|| unsafe {
        let platform = LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let reader =
            LoadLibraryExW(w!("mfreadwrite.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        macro_rules! symbol {
            ($module:expr, $name:literal, $sig:ty) => {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $sig>(GetProcAddress(
                    $module,
                    PCSTR(concat!($name, "\0").as_ptr()),
                )?)
            };
        }
        Some(Api {
            start: symbol!(platform, "MFStartup", Start),
            stop: symbol!(platform, "MFShutdown", Stop),
            stream: symbol!(platform, "MFCreateMFByteStreamOnStream", Stream),
            reader: symbol!(reader, "MFCreateSourceReaderFromByteStream", Reader),
            attributes: symbol!(platform, "MFCreateAttributes", Attributes),
            media_type: symbol!(platform, "MFCreateMediaType", MediaType),
        })
    })
    .as_ref()
    .ok_or("Windows no dispone de Media Foundation para reproducir este GIF.")
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Runtime(Stop);
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.0)();
        }
    }
}
struct Lock(IMFMediaBuffer);
impl Drop for Lock {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Unlock();
        }
    }
}

fn u32be(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?))
}

// Accept ordinary non-fragmented MP4 only. Check that every track refers to
// its own media data, and preflight the advertised video sample count.
fn boxes(mut data: &[u8]) -> Option<Vec<(&[u8], &[u8])>> {
    let mut result = Vec::new();
    while !data.is_empty() {
        let size = u32be(data)? as usize;
        if result.len() >= 128 || size < 8 {
            return None;
        }
        result.push((data.get(4..8)?, data.get(8..size)?));
        data = data.get(size..)?;
    }
    Some(result)
}
fn child<'a>(data: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let mut found = boxes(data)?.into_iter().filter(|(key, _)| *key == name);
    let (_, value) = found.next()?;
    found.next().is_none().then_some(value)
}
fn video_samples(data: &[u8]) -> Option<usize> {
    if data.get(4..8)? != b"ftyp"
        || child(data, b"ftyp")?.len() < 8
        || child(data, b"mdat")?.is_empty()
    {
        return None;
    }
    let mut samples = None;
    for (kind, track) in boxes(child(data, b"moov")?)? {
        if kind != b"trak" {
            continue;
        }
        let media = child(track, b"mdia")?;
        let info = child(media, b"minf")?;
        let dref = child(child(info, b"dinf")?, b"dref")?;
        // One self-contained data entry (url box, flag 1, no location).
        if dref.get(4..)? != b"\0\0\0\x01\0\0\0\x0curl \0\0\0\x01" {
            return None;
        }
        if child(media, b"hdlr")?.get(8..12)? == b"vide" {
            if samples.is_some() {
                return None;
            }
            let sizes = child(child(info, b"stbl")?, b"stsz")?;
            samples = Some(u32be(sizes.get(8..)?)? as usize);
        }
    }
    samples
}

fn rgba(
    bytes: &[u8],
    stride: i32,
    (w, h): (u32, u32),
    (tw, th): (u32, u32),
) -> Result<Vec<u8>, &'static str> {
    let pitch = stride.unsigned_abs() as usize;
    if pitch < w as usize * 4 || bytes.len() < pitch * (h as usize - 1) + w as usize * 4 {
        return Err(BAD);
    }
    let mut pixels = Vec::with_capacity((tw * th * 4) as usize);
    for y in 0..th {
        let row = y * h / th;
        let offset = (if stride < 0 { h - 1 - row } else { row }) as usize * pitch;
        for x in 0..tw {
            let i = offset + (x * w / tw * 4) as usize;
            pixels.extend_from_slice(&[bytes[i + 2], bytes[i + 1], bytes[i], 255]);
        }
    }
    Ok(pixels)
}

pub(super) fn decode(
    bytes: &[u8],
    surface: GifSurface,
    cancelled: impl Fn() -> bool,
) -> Result<DecodedAnimation, String> {
    if cancelled() {
        return Err(CANCELLED.into());
    }
    if bytes.len() > MAX_BYTES {
        return Err(LIMIT.into());
    }
    let count = video_samples(bytes).ok_or(BAD)?;
    if !(2..=400).contains(&count) {
        return Err(LIMIT.into());
    }
    decode_inner(bytes, surface, count, cancelled).map_err(String::from)
}

fn decode_inner(
    bytes: &[u8],
    surface: GifSurface,
    count: usize,
    cancelled: impl Fn() -> bool,
) -> Result<DecodedAnimation, &'static str> {
    let api = api()?;
    // All COM objects are scoped to this worker and dropped before MFShutdown.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|_| BAD)?;
        let _com = Apartment;
        (api.start)(MF_VERSION, MFSTARTUP_NOSOCKET)
            .ok()
            .map_err(|_| BAD)?;
        let _runtime = Runtime(api.stop);
        let memory = SHCreateMemStream(Some(bytes)).ok_or(BAD)?;
        macro_rules! create {
            ($kind:ty, $call:expr) => {{
                let mut ptr = std::ptr::null_mut();
                ($call)(&mut ptr).ok().map_err(|_| BAD)?;
                if ptr.is_null() {
                    return Err(BAD);
                }
                <$kind>::from_raw(ptr)
            }};
        }
        let stream = create!(IMFByteStream, |p| (api.stream)(memory.as_raw(), p));
        let attrs = create!(IMFAttributes, |p| (api.attributes)(p, 2));
        attrs
            .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
            .map_err(|_| BAD)?;
        attrs
            .SetUINT32(&MF_SOURCE_READER_DISABLE_DXVA, 1)
            .map_err(|_| BAD)?;
        let reader = create!(IMFSourceReader, |p| (api.reader)(
            stream.as_raw(),
            attrs.as_raw(),
            p
        ));
        reader
            .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
            .map_err(|_| BAD)?;
        reader.SetStreamSelection(VIDEO, true).map_err(|_| BAD)?;
        let input = reader.GetNativeMediaType(VIDEO, 0).map_err(|_| BAD)?;
        if input.GetGUID(&MF_MT_SUBTYPE).map_err(|_| BAD)? != MFVideoFormat_H264 {
            return Err(BAD);
        }
        let size = input.GetUINT64(&MF_MT_FRAME_SIZE).map_err(|_| BAD)?;
        let canvas = ((size >> 32) as u32, size as u32);
        let (w, h) = canvas;
        if !(1..=1024).contains(&w)
            || !(1..=1024).contains(&h)
            || w as usize * h as usize * count > 64_000_000
        {
            return Err(LIMIT);
        }
        let target = surface.frame_size(w, h, count);
        let output = create!(IMFMediaType, api.media_type);
        output
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|_| BAD)?;
        output
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(|_| BAD)?;
        reader
            .SetCurrentMediaType(VIDEO, None, &output)
            .map_err(|_| BAD)?;
        let mut frames = Vec::with_capacity(count);
        for _ in 0..count + 16 {
            if cancelled() {
                return Err(CANCELLED);
            }
            let mut flags = 0;
            let mut sample = None;
            reader
                .ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample))
                .map_err(|_| BAD)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(BAD);
            }
            if let Some(sample) = sample {
                if frames.len() >= count {
                    return Err(LIMIT);
                }
                let actual = reader.GetCurrentMediaType(VIDEO).map_err(|_| BAD)?;
                if actual.GetUINT64(&MF_MT_FRAME_SIZE).map_err(|_| BAD)? != size
                    || actual.GetGUID(&MF_MT_SUBTYPE).map_err(|_| BAD)? != MFVideoFormat_RGB32
                {
                    return Err(BAD);
                }
                let stride = actual
                    .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                    .map(|v| v as i32)
                    .unwrap_or(-(w as i32) * 4);
                let duration = sample
                    .GetSampleDuration()
                    .unwrap_or(333_333)
                    .clamp(10_000, 100_000_000);
                let buffer = sample.ConvertToContiguousBuffer().map_err(|_| BAD)?;
                let mut p = std::ptr::null_mut();
                let (mut capacity, mut length) = (0, 0);
                buffer
                    .Lock(&mut p, Some(&mut capacity), Some(&mut length))
                    .map_err(|_| BAD)?;
                let _lock = Lock(buffer);
                if p.is_null() || length > capacity || length > 8 * 1024 * 1024 {
                    return Err(BAD);
                }
                // IMFMediaBuffer guarantees this slice until this lock drops.
                let data = std::slice::from_raw_parts(p, length as usize);
                let pixels = rgba(data, stride, canvas, target)?;
                frames.push((
                    target.0,
                    target.1,
                    pixels,
                    Duration::from_nanos(duration as u64 * 100),
                ));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return if frames.len() >= 2 {
                    Ok(DecodedAnimation { canvas, frames })
                } else {
                    Err(BAD)
                };
            }
        }
    }
    Err(BAD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_six_silent_mp4_frames_in_memory() {
        let bytes = include_bytes!("motion_test.mp4");
        assert_eq!(video_samples(bytes), Some(6));
        let mut invalid = bytes.to_vec();
        let offset = invalid.windows(4).position(|w| w == b"url ").unwrap();
        invalid[offset + 7] = 0;
        assert!(video_samples(&invalid).is_none());
        if api().is_err() {
            return;
        } // Optional Windows Media Feature Pack.
        let animation = decode(bytes, GifSurface::Chat, || false).unwrap();
        assert_eq!(animation.canvas, (64, 48));
        assert_eq!(animation.frames.len(), 6);
        assert_ne!(animation.frames[0].2, animation.frames[5].2);
        assert_eq!(animation.frames[0].3, Duration::from_millis(100));
    }

    #[test]
    fn rejects_non_video_and_obeys_cancellation() {
        assert!(decode(b"GIF89a", GifSurface::Viewer, || false).is_err());
        assert_eq!(
            decode(&[], GifSurface::Viewer, || true).unwrap_err(),
            CANCELLED
        );
        assert!(video_samples(b"\xff\xff\xff\xffftyp").is_none());
    }
    #[test]
    fn converts_bottom_up_bgr_with_row_padding_and_checks_bounds() {
        let data = [1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0];
        assert_eq!(
            rgba(&data, -8, (1, 2), (1, 2)).unwrap(),
            [6, 5, 4, 255, 3, 2, 1, 255]
        );
        assert!(rgba(&data[..11], 8, (1, 2), (1, 2)).is_err());
    }
}
