use super::*;
use std::{borrow::Cow, cell::Cell, fs, io::Cursor, path::PathBuf};

const LIMIT: u64 = 25 * 1024 * 1024;

struct Directory(PathBuf);

impl Directory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("nd-gif-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn assert_empty(&self) {
        assert!(fs::read_dir(&self.0).unwrap().next().is_none());
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("fixture.gif"));
        let _ = fs::remove_dir(&self.0);
    }
}

#[test]
fn full_disk_during_spill_or_later_cleans_up_partial_gif() {
    let dir = Directory::new();
    for fail_at in [1, 3] {
        let source = Cursor::new(b"GIF89a").chain(io::repeat(0).take(3 * 1024 * 1024));
        let mut writes = 0;
        let result = AnimationBody::read_with_writer(
            source,
            None,
            LIMIT,
            Some(&dir.0),
            || false,
            |file, chunk| {
                writes += 1;
                if writes == fail_at {
                    file.write_all(&chunk[..1])?;
                    return Err(io::Error::from(io::ErrorKind::StorageFull));
                }
                file.write_all(chunk)
            },
        );
        assert!(result.err().unwrap().contains("espacio"));
        assert_eq!(writes, fail_at);
        dir.assert_empty();
    }
}

fn gif_with_comment(large: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut bytes, 640, 4, &[0, 0, 0, 255, 0, 0]).unwrap();
        if large {
            // Several valid comment blocks, with only two small decoded frames.
            let comment = [b'g'; 8192];
            for _ in 0..256 {
                encoder
                    .write_raw_extension(gif::AnyExtension(0xfe), &[&comment])
                    .unwrap();
            }
        }
        for index in 0..2 {
            let pixels = [index; 640 * 4];
            encoder
                .write_frame(&gif::Frame {
                    width: 640,
                    height: 4,
                    delay: 4 + u16::from(index),
                    buffer: Cow::Borrowed(&pixels),
                    ..Default::default()
                })
                .unwrap();
        }
    }
    bytes
}

struct ShortReads<'a, R> {
    reader: R,
    read: &'a Cell<usize>,
}

impl<R: Read> Read for ShortReads<'_, R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let end = bytes.len().min(4093);
        let count = self.reader.read(&mut bytes[..end])?;
        self.read.set(self.read.get() + count);
        Ok(count)
    }
}

#[test]
fn chunked_gif_uses_an_exclusive_temporary_and_matches_chat_and_viewer_frames() {
    let directory = Directory::new();
    let bytes = gif_with_comment(true);
    assert!(bytes.len() > GIF_MEMORY_BYTES);
    for surface in [GifSurface::Chat, GifSurface::Viewer] {
        let received = Cell::new(0);
        let source = ShortReads {
            reader: Cursor::new(&bytes),
            read: &received,
        };
        let body = AnimationBody::read(source, None, LIMIT, Some(&directory.0), || false).unwrap();
        let AnimationBody::GifFile(ref file) = body else {
            panic!("Expected a streamed GIF")
        };
        assert_eq!(file.metadata().unwrap().len(), bytes.len() as u64);
        assert_eq!(received.get(), bytes.len());
        for entry in fs::read_dir(&directory.0).unwrap() {
            assert!(
                File::open(entry.unwrap().path()).is_err(),
                "Opening another reader must fail"
            );
        }
        let actual = body.decode(surface, || false).unwrap();
        let expected = decode_animation_for(&bytes, surface, || false).unwrap();
        assert_eq!(actual.canvas, (640, 4));
        assert_eq!(actual.frames, expected.frames);
        directory.assert_empty();
    }
}

#[test]
fn small_gif_webp_and_unavailable_scratch_keep_the_bounded_bytes_path() {
    let directory = Directory::new();
    let small = gif_with_comment(false);
    let body = AnimationBody::read(
        Cursor::new(&small),
        Some(small.len() as u64),
        LIMIT,
        Some(&directory.0),
        || false,
    )
    .unwrap();
    assert!(matches!(body, AnimationBody::Bytes(bytes) if bytes == small));

    // WebP routing uses RIFF bytes even when the content is large and invalid.
    let mut webp = vec![0; GIF_MEMORY_BYTES + 1];
    webp[..12].copy_from_slice(b"RIFF\0\0\0\0WEBP");
    let body = AnimationBody::read(Cursor::new(&webp), None, LIMIT, Some(&directory.0), || {
        false
    })
    .unwrap();
    assert!(matches!(body, AnimationBody::Bytes(ref bytes) if *bytes == webp));
    assert!(
        body.decode(GifSurface::Chat, || false)
            .unwrap_err()
            .starts_with("Decodificación WebP")
    );

    let large = gif_with_comment(true);
    let absent = directory.0.join("absent");
    for scratch in [None, Some(absent.as_path())] {
        let body =
            AnimationBody::read(Cursor::new(&large), None, LIMIT, scratch, || false).unwrap();
        assert!(matches!(body, AnimationBody::Bytes(ref bytes) if *bytes == large));
        assert_eq!(
            body.decode(GifSurface::Chat, || false)
                .unwrap()
                .frames
                .len(),
            2
        );
    }
    directory.assert_empty();
}

#[test]
fn limit_interruption_and_fast_close_release_partially_or_fully_downloaded_gif() {
    let directory = Directory::new();
    let source = || Cursor::new(b"GIF89a").chain(io::repeat(0));
    let limit = (GIF_MEMORY_BYTES + 65_536) as u64;
    let error = AnimationBody::read(source(), None, limit, Some(&directory.0), || false)
        .err()
        .unwrap();
    assert_eq!(error, crate::ui::media_limit::error(limit));
    directory.assert_empty();

    let received = Cell::new(0);
    let reader = ShortReads {
        reader: source(),
        read: &received,
    };
    let error = AnimationBody::read(reader, None, LIMIT, Some(&directory.0), || {
        received.get() > limit as usize
    })
    .err()
    .unwrap();
    assert_eq!(error, "Carga de imagen cancelada.");
    directory.assert_empty();

    struct Fails;
    impl Read for Fails {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::UnexpectedEof.into())
        }
    }
    let error = AnimationBody::read(
        source().take(limit).chain(Fails),
        None,
        LIMIT,
        Some(&directory.0),
        || false,
    )
    .err()
    .unwrap();
    assert_eq!(error, "La descarga de la imagen se interrumpió.");
    directory.assert_empty();

    let bytes = gif_with_comment(true);
    let body = AnimationBody::read(Cursor::new(bytes), None, LIMIT, Some(&directory.0), || {
        false
    })
    .unwrap();
    let calls = Cell::new(0);
    let error = body
        .decode(GifSurface::Viewer, || {
            calls.set(calls.get() + 1);
            calls.get() >= 4
        })
        .unwrap_err();
    assert_eq!(error, CANCELLED);
    directory.assert_empty();
}

#[test]
#[ignore = "offline GIF memory comparison using new processes"]
fn compare_large_gif_storage() {
    use std::{io::BufWriter, os::windows::process::CommandExt, process::Command};

    let directory = Directory::new();
    let path = directory.0.join("fixture.gif");
    let palette: Vec<u8> = (0..=255).flat_map(|value| [value; 3]).collect();
    let writer = BufWriter::new(File::create(&path).unwrap());
    let mut encoder = gif::Encoder::new(writer, 512, 512, &palette).unwrap();
    let mut random = 0x738a_4c21_u32;
    let mut pixels = vec![0; 512 * 512];
    for index in 0..44 {
        for pixel in &mut pixels {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            *pixel = random as u8;
        }
        encoder
            .write_frame(&gif::Frame {
                width: 512,
                height: 512,
                delay: 2 + index % 5,
                buffer: Cow::Borrowed(&pixels),
                ..Default::default()
            })
            .unwrap();
    }
    encoder.into_inner().unwrap().flush().unwrap();
    let bytes = fs::metadata(&path).unwrap().len();
    assert!(
        (14 * 1024 * 1024..=16 * 1024 * 1024).contains(&bytes),
        "GIF size: {bytes}"
    );
    let module = module_path!().split_once("::").unwrap().1;
    let test = format!("{module}::measure_gif_storage_process");
    let mut expected_hash = None;
    // Alternate the order against the same file and a normally warm OS cache.
    for mode in ["bytes", "spool", "spool", "bytes", "bytes", "spool"] {
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test, "--ignored", "--nocapture"])
            .env("NOTDISCORD_GIF_BENCH_MODE", mode)
            .env("NOTDISCORD_GIF_BENCH_INPUT", &path)
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success(),
            "{stdout}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let line = stdout
            .lines()
            .find_map(|line| line.find("GIF_BENCH ").map(|start| &line[start..]))
            .expect("child must measure exactly one GIF");
        let hash = line
            .split_once("frame_sha256=")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap();
        assert_eq!(
            hash,
            expected_hash
                .get_or_insert_with(|| hash.to_owned())
                .as_str()
        );
        println!("{line}");
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
    }
}

#[test]
#[ignore = "subprocess for compare_large_gif_storage"]
fn measure_gif_storage_process() {
    use sha2::{Digest, Sha256};
    use std::{
        mem::size_of,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };
    use windows::Win32::System::{
        ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
        },
        Threading::{GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS},
    };

    let Ok(mode) = std::env::var("NOTDISCORD_GIF_BENCH_MODE") else {
        return;
    };
    let path = PathBuf::from(std::env::var_os("NOTDISCORD_GIF_BENCH_INPUT").unwrap());
    let input = File::open(&path).unwrap();
    let encoded = input.metadata().unwrap().len();
    let memory = || {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
            ..Default::default()
        };
        unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                std::ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
                counters.cb,
            )
        }
        .unwrap();
        (
            counters.PrivateWorkingSetSize,
            counters.PrivateUsage,
            counters.PeakPagefileUsage,
        )
    };
    let io_counts = || {
        let mut counters = IO_COUNTERS::default();
        unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut counters) }.unwrap();
        counters
    };
    let (started, starting) = mpsc::sync_channel(0);
    let (done, waiting) = mpsc::channel();
    let sampler = thread::spawn(move || {
        let baseline = memory();
        started.send(()).unwrap();
        let mut peak = baseline;
        loop {
            let current = memory();
            peak = (
                peak.0.max(current.0),
                peak.1.max(current.1),
                peak.2.max(current.2),
            );
            if !matches!(
                waiting.recv_timeout(Duration::from_millis(2)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                return (baseline, peak);
            }
        }
    });
    starting.recv().unwrap();
    let before_io = io_counts();
    let started = Instant::now();
    let body = match mode.as_str() {
        "bytes" => AnimationBody::Bytes(
            super::super::response_bytes_cancellable(input, None, LIMIT, || false).unwrap(),
        ),
        "spool" => AnimationBody::read(input, None, LIMIT, path.parent(), || false).unwrap(),
        _ => panic!("Unexpected benchmark mode"),
    };
    assert_eq!(matches!(body, AnimationBody::GifFile(_)), mode == "spool");
    let download = started.elapsed();
    let image = body.decode(GifSurface::Viewer, || false).unwrap();
    let decoded = started.elapsed();
    let after_io = io_counts();
    let end_memory = memory();
    done.send(()).unwrap();
    let (baseline, sampled) = sampler.join().unwrap();
    let resident = sampled.0.max(end_memory.0);
    let commit = sampled.1.max(end_memory.1);
    let commit_high_water = sampled.2.max(end_memory.2);

    assert_eq!(image.canvas, (512, 512));
    assert_eq!(image.frames.len(), 44);
    let mut sha = Sha256::new();
    for (width, height, pixels, duration) in &image.frames {
        sha.update(width.to_le_bytes());
        sha.update(height.to_le_bytes());
        sha.update(duration.as_nanos().to_le_bytes());
        sha.update(pixels);
    }
    println!(
        "GIF_BENCH mode={mode} encoded_bytes={encoded} prep_ms={:.2} ready_ms={:.2} baseline_private_resident={} peak_private_resident={resident} baseline_private_commit={} peak_private_commit={commit} peak_commit_high_water={commit_high_water} logical_read_bytes={} logical_write_bytes={} frame_sha256={:x}",
        download.as_secs_f64() * 1000.,
        decoded.as_secs_f64() * 1000.,
        baseline.0,
        baseline.1,
        after_io.ReadTransferCount - before_io.ReadTransferCount,
        after_io.WriteTransferCount - before_io.WriteTransferCount,
        sha.finalize(),
    );
}
