//! Temporary storage for one playback request. The source never reaches a cache.
use super::{
    DecodedAnimation, GifSurface, decode_animation_for, decode_gif, image_spool, read_body_chunks,
};
use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom, Write},
    path::Path,
};

const GIF_MEMORY_BYTES: usize = 2 * 1024 * 1024;
const CANCELLED: &str = "Carga del GIF cancelada.";

pub(super) enum AnimationBody {
    Bytes(Vec<u8>),
    GifFile(File),
}

impl AnimationBody {
    pub(super) fn read(
        source: impl Read,
        advertised: Option<u64>,
        limit: u64,
        scratch: Option<&Path>,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, String> {
        Self::read_with_writer(
            source,
            advertised,
            limit,
            scratch,
            cancelled,
            File::write_all,
        )
    }

    fn read_with_writer(
        source: impl Read,
        advertised: Option<u64>,
        limit: u64,
        mut scratch: Option<&Path>,
        cancelled: impl Fn() -> bool,
        mut write: impl FnMut(&mut File, &[u8]) -> io::Result<()>,
    ) -> Result<Self, String> {
        let mut body = Self::Bytes(Vec::new());
        let write_error = |error: io::Error| {
            if error.kind() == io::ErrorKind::StorageFull {
                "No hay espacio para abrir el GIF. Libera espacio y reintenta.".to_owned()
            } else {
                "No se pudo guardar el GIF temporal.".to_owned()
            }
        };
        read_body_chunks(source, advertised, limit, cancelled, |chunk| {
            match &mut body {
                Self::Bytes(bytes) => {
                    // Trust the actual signature and byte count, including chunked
                    // downloads and GIFs delivered through extensionless URLs.
                    if bytes.len() + chunk.len() > GIF_MEMORY_BYTES
                        && matches!(bytes.get(..6), Some(b"GIF87a" | b"GIF89a"))
                        && let Some(directory) = scratch.take()
                        && let Ok(mut file) = image_spool::create_seekable(directory)
                    {
                        write(&mut file, bytes).map_err(write_error)?;
                        write(&mut file, chunk).map_err(write_error)?;
                        body = Self::GifFile(file);
                    } else {
                        // A missing or unavailable directory leaves the same
                        // response in memory under the configured download limit.
                        bytes.extend_from_slice(chunk);
                    }
                }
                Self::GifFile(file) => write(file, chunk).map_err(write_error)?,
            }
            Ok(())
        })?;
        Ok(body)
    }

    pub(super) fn decode(
        self,
        surface: GifSurface,
        cancelled: impl Fn() -> bool,
    ) -> Result<DecodedAnimation, String> {
        if cancelled() {
            return Err(CANCELLED.into());
        }
        match self {
            Self::Bytes(bytes) => decode_animation_for(&bytes, surface, cancelled),
            Self::GifFile(mut file) => {
                file.rewind()
                    .map_err(|_| "No se pudo leer el GIF temporal.")?;
                let reader = BufReader::with_capacity(
                    32 * 1024,
                    CancelledFile {
                        file,
                        cancelled: &cancelled,
                    },
                );
                let result = decode_gif(reader, surface, &cancelled);
                if cancelled() {
                    Err(CANCELLED.into())
                } else {
                    result
                }
            }
        }
    }
}

struct CancelledFile<'a, F> {
    file: File,
    cancelled: &'a F,
}

impl<F: Fn() -> bool> Read for CancelledFile<'_, F> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if (self.cancelled)() {
            return Err(io::Error::other(CANCELLED));
        }
        self.file.read(bytes)
    }
}

impl<F> Seek for CancelledFile<'_, F> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

#[cfg(test)]
#[path = "gif_body_tests.rs"]
mod tests;
