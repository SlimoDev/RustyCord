//! Explicit, anonymous downloads. Neither response headers nor the URL can
//! choose the destination. Publish only a complete, Internet-marked file.
use super::resources;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

const KNOWN_LIMIT: u64 = 1024 * 1024 * 1024;
const UNKNOWN_LIMIT: u64 = 128 * 1024 * 1024;
const INCOMPLETE: &str = "El tamaño recibido no coincide con el original. Vuelve a descargarlo.";
const EXISTS: &str = "Ya existe un archivo con ese nombre. Elige otro nombre para conservarlo.";

#[derive(Debug)]
pub(super) enum Failure {
    Expired,
    Cancelled,
    Error(String),
}

fn error(message: &str) -> Failure {
    Failure::Error(message.into())
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), Failure> {
    if cancel.load(Ordering::Acquire) {
        Err(Failure::Cancelled)
    } else {
        Ok(())
    }
}

fn reserved(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn invalid_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
        | '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// Only a suggestion for the Save dialog. Preserve the real final suffix when
/// shortening a long name and neutralize scripts, launchers and shortcuts.
pub(super) fn safe_name(raw: &str) -> String {
    let name: String = raw
        .chars()
        .map(|c| if invalid_char(c) { '_' } else { c })
        .collect();
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if name.is_empty() {
        return "adjunto".into();
    }
    let suffix = name
        .rsplit_once('.')
        .map(|(_, ext)| ext)
        .filter(|ext| ext.encode_utf16().count() <= 20)
        .unwrap_or("");
    let mut result = if name.encode_utf16().count() > 160 {
        let mut units = 0;
        let mut base: String = name
            .chars()
            .take_while(|c| {
                units += c.len_utf16();
                units <= 135
            })
            .collect();
        if !suffix.is_empty() {
            base.push('.');
            base.push_str(suffix);
        }
        base
    } else {
        name.to_owned()
    };
    result.truncate(result.trim_end_matches([' ', '.']).len());
    if reserved(&result) {
        result.insert(0, '_');
    }
    if let Some((_, ext)) = result.rsplit_once('.')
        && matches!(
            ext.to_ascii_lowercase().as_str(),
            "exe"
                | "com"
                | "scr"
                | "pif"
                | "cmd"
                | "bat"
                | "vbs"
                | "vbe"
                | "wsf"
                | "wsh"
                | "js"
                | "jse"
                | "ps1"
                | "psm1"
                | "psd1"
                | "psc1"
                | "msi"
                | "msp"
                | "mst"
                | "msix"
                | "msixbundle"
                | "appx"
                | "appxbundle"
                | "appinstaller"
                | "application"
                | "gadget"
                | "jar"
                | "reg"
                | "inf"
                | "cpl"
                | "dll"
                | "ocx"
                | "sys"
                | "hta"
                | "chm"
                | "hlp"
                | "msc"
                | "lnk"
                | "url"
                | "scf"
                | "website"
                | "search-ms"
                | "library-ms"
                | "settingcontent-ms"
                | "diagcab"
                | "sct"
                | "sh"
                | "py"
                | "pyw"
        )
    {
        result.push_str(".download");
    }
    result
}

fn source(raw: &str) -> Result<url::Url, Failure> {
    let invalid = || error("El enlace no corresponde a un adjunto de Discord.");
    if raw.len() > 8192 || raw.contains('\\') || raw.chars().any(char::is_control) {
        return Err(invalid());
    }
    let url = url::Url::parse(raw).map_err(|_| invalid())?;
    let valid_id = |id: &str| {
        id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|n| n != 0)
    };
    let mut segments = url.path_segments().ok_or_else(invalid)?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !matches!(
            url.host_str(),
            Some("cdn.discordapp.com" | "media.discordapp.net")
        )
        || !matches!(
            segments.next(),
            Some("attachments" | "ephemeral-attachments")
        )
        || !segments.next().is_some_and(valid_id)
        || !segments.next().is_some_and(valid_id)
        || !segments.next().is_some_and(|file| {
            !file.is_empty()
                && !["%2f", "%5c", "%00"]
                    .iter()
                    .any(|bad| file.to_ascii_lowercase().contains(*bad))
        })
        || segments.next().is_some()
    {
        return Err(invalid());
    }
    let now = chrono::Utc::now().timestamp().max(0) as u64;
    if url.query_pairs().any(|(key, value)| {
        key == "ex" && u64::from_str_radix(&value, 16).is_ok_and(|expires| expires <= now)
    }) {
        return Err(Failure::Expired);
    }
    Ok(url)
}

fn check_destination(destination: &Path) -> Result<(), Failure> {
    let name = destination
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if !destination.is_absolute()
        || name.is_empty()
        || reserved(name)
        || name.chars().any(invalid_char)
        || name.ends_with([' ', '.'])
    {
        return Err(error("Elige un nombre de archivo válido para Windows."));
    }
    if destination
        .try_exists()
        .map_err(|_| error("No se pudo comprobar el destino."))?
    {
        return Err(error(EXISTS));
    }
    Ok(())
}

pub(super) fn fetch(
    url: &str,
    destination: &Path,
    expected: u64,
    cancel: &AtomicBool,
    received: &AtomicU64,
) -> Result<(), Failure> {
    received.store(0, Ordering::Relaxed);
    check_cancel(cancel)?;
    let url = source(url)?;
    check_destination(destination)?;
    check_size(expected, None)?;
    let client = resources::client().ok_or_else(|| error("No se pudo iniciar la descarga."))?;
    if !resources::cdn_ready() {
        return Err(error(
            "Discord limitó las descargas. Inténtalo de nuevo más tarde.",
        ));
    }
    // The shared blocking client times out each stalled read after 15s.
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .send()
        .map_err(|_| error("No se pudo descargar el adjunto. Comprueba la conexión."))?;
    check_cancel(cancel)?;
    match response.status().as_u16() {
        200 => {}
        401 | 403 | 404 | 410 => return Err(Failure::Expired),
        429 => {
            resources::cdn_rate_limited(response.headers());
            return Err(error(
                "Discord limitó las descargas. Inténtalo de nuevo más tarde.",
            ));
        }
        _ => return Err(error("El servidor no entregó el adjunto completo.")),
    }
    let advertised = response.content_length();
    save(
        response,
        destination,
        expected,
        advertised,
        cancel,
        received,
    )
}

fn check_size(expected: u64, advertised: Option<u64>) -> Result<Option<u64>, Failure> {
    if expected > KNOWN_LIMIT || advertised.is_some_and(|n| n > KNOWN_LIMIT) {
        return Err(error("Este adjunto supera el límite de descarga de 1 GiB."));
    }
    if expected != 0 && advertised.is_some_and(|n| n != expected) {
        return Err(error(INCOMPLETE));
    }
    Ok(advertised.or((expected != 0).then_some(expected)))
}

struct Partial(PathBuf);
impl Drop for Partial {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.0);
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
}

fn zone_path(path: &Path) -> PathBuf {
    let mut zone = path.as_os_str().to_owned();
    zone.push(":Zone.Identifier");
    zone.into()
}

fn publish(mut partial: Partial, destination: &Path, cancel: &AtomicBool) -> Result<(), Failure> {
    // Do not include the signed attachment URL in the alternate data stream.
    fs::write(zone_path(&partial.0), b"[ZoneTransfer]\r\nZoneId=3\r\n").map_err(|_| {
        error("No se pudo marcar la descarga de Internet. Elige una carpeta en un disco NTFS.")
    })?;
    check_cancel(cancel)?;
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let from = wide(&partial.0);
    let to = wide(destination);
    // Same directory, no REPLACE_EXISTING. A competing save wins without data loss.
    // SAFETY: both buffers remain valid and NUL-terminated through this call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 8) } == 0 {
        return Err(
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::AlreadyExists {
                error(EXISTS)
            } else {
                error("No se pudo guardar el archivo. Elige otro nombre o carpeta.")
            },
        );
    }
    partial.0.clear();
    Ok(())
}

fn save(
    mut input: impl Read,
    destination: &Path,
    expected: u64,
    advertised: Option<u64>,
    cancel: &AtomicBool,
    received: &AtomicU64,
) -> Result<(), Failure> {
    let length = check_size(expected, advertised)?;
    let limit = length.unwrap_or(UNKNOWN_LIMIT);
    check_cancel(cancel)?;
    let path = destination.with_file_name(format!(
        ".notdiscord-{}.part",
        uuid::Uuid::new_v4().simple()
    ));
    let handle = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(&path)
        .map_err(|_| error("No se pudo crear el archivo. Comprueba los permisos de la carpeta."))?;
    // Declare the file after the guard so Windows closes it before cleanup.
    let partial = Partial(path);
    let mut file = handle;
    let start = std::time::Instant::now();
    let mut total = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    let io_failure = |_| error("No se pudo escribir el archivo. Comprueba el espacio disponible.");
    loop {
        check_cancel(cancel)?;
        if start.elapsed().as_secs() >= 3600 {
            return Err(error("La descarga tardó demasiado. Inténtalo de nuevo."));
        }
        let count = input
            .read(&mut buffer)
            .map_err(|_| error("Se interrumpió la descarga del adjunto."))?;
        if count == 0 {
            break;
        }
        total += count as u64;
        if total > limit {
            return Err(if length.is_none() {
                error("Este adjunto sin tamaño conocido supera el límite de 128 MiB.")
            } else {
                error(INCOMPLETE)
            });
        }
        file.write_all(&buffer[..count]).map_err(io_failure)?;
        received.store(total, Ordering::Relaxed);
    }
    if length.is_some_and(|n| n != total) || total == 0 && length.is_none() {
        return Err(error(INCOMPLETE));
    }
    file.sync_all().map_err(io_failure)?;
    drop(file);
    publish(partial, destination, cancel)
}

/// Only for playback. Saving a file of another type never invokes a decoder.
pub(super) fn check_media(path: &Path) -> Result<(), String> {
    let mut prefix = Vec::with_capacity(64);
    fs::File::open(path)
        .and_then(|file| file.take(64).read_to_end(&mut prefix))
        .map_err(|_| "No se pudo leer el archivo para reproducirlo.")?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if media_signature(&prefix, &ext) {
        Ok(())
    } else {
        Err("El contenido no coincide con un formato multimedia compatible. Puedes descargar el original.".into())
    }
}

fn media_signature(b: &[u8], ext: &str) -> bool {
    if b.len() < 4 {
        return false;
    }
    match ext {
        "mp4" | "m4a" | "m4v" | "mov" => {
            b.len() >= 12
                && (&b[4..8] == b"ftyp"
                    || ext == "mov" && matches!(&b[4..8], b"moov" | b"mdat" | b"wide"))
        }
        "webm" | "weba" => b.starts_with(b"\x1a\x45\xdf\xa3"),
        "ogg" | "opus" | "ogv" => b.starts_with(b"OggS\0"),
        "flac" => b.starts_with(b"fLaC"),
        "wav" => b.len() >= 12 && matches!(&b[..4], b"RIFF" | b"RF64") && &b[8..12] == b"WAVE",
        "mp3" | "aac" if b.starts_with(b"ID3") => b.len() >= 10 && (2..=4).contains(&b[3]),
        "mp3" => {
            b[0] == 0xff
                && b[1] & 0xe0 == 0xe0
                && b[1] & 0x18 != 0x08
                && b[1] & 0x06 != 0
                && b[2] & 0xf0 != 0xf0
                && b[2] & 0x0c != 0x0c
        }
        "aac" => b.starts_with(b"ADIF") || b[0] == 0xff && b[1] & 0xf6 == 0xf0,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggestions_never_take_a_path_or_launch_shortcut() {
        assert_eq!(safe_name("informe.html"), "informe.html");
        assert_eq!(safe_name(" .. "), "adjunto");
        assert_eq!(safe_name("NUl .txt"), "_NUl .txt");
        assert_eq!(safe_name("LPT¹.ogg"), "_LPT¹.ogg");
        assert_eq!(
            safe_name("foto.jpg\u{202e}.ExE. "),
            "foto.jpg_.ExE.download"
        );
        let suggested = safe_name(&format!("..\\C:/{}:test.lnk", "🐱".repeat(160)));
        assert!(suggested.ends_with(".lnk.download") && !suggested.contains(['\\', '/', ':']));
        assert!(suggested.encode_utf16().count() < 200);
    }
    #[test]
    fn only_discord_attachment_paths_and_live_signatures() {
        assert!(
            source("https://cdn.discordapp.com/attachments/1/2/voz%20uno.ogg?ex=ffffffff&hm=t")
                .is_ok()
        );
        assert!(source("https://media.discordapp.net/ephemeral-attachments/1/2/a").is_ok());
        assert!(matches!(
            source("https://cdn.discordapp.com/attachments/1/2/f?ex=1"),
            Err(Failure::Expired)
        ));
        for bad in [
            "http://cdn.discordapp.com/attachments/1/2/f",
            "https://cdn.discordapp.com.example.org/attachments/1/2/f",
            "https://user@cdn.discordapp.com/attachments/1/2/f",
            "https://cdn.discordapp.com:8443/attachments/1/2/f",
            "https://cdn.discordapp.com/avatars/1/2/f",
            "https://cdn.discordapp.com/attachments/1/f",
            "https://cdn.discordapp.com/attachments/1/2/a%2Fb",
            "https://cdn.discordapp.com/attachments/a/2/f",
            "https://cdn.discordapp.com/attachments/1/2/f/extra",
        ] {
            assert!(matches!(source(bad), Err(Failure::Error(_))), "{bad}");
        }
    }
    #[test]
    fn playback_selects_container_signatures_not_mime_or_filename_alone() {
        for (ext, header) in [
            ("ogg", b"OggS\0".as_slice()),
            ("mp4", b"\0\0\0\x18ftypisom"),
            ("wav", b"RIFF....WAVE"),
            ("webm", b"\x1a\x45\xdf\xa3"),
            ("mp3", b"\xff\xfb\x90\x00"),
            ("aac", b"\xff\xf1\x00\x00"),
            ("flac", b"fLaC"),
        ] {
            assert!(media_signature(header, ext));
            assert!(!media_signature(b"<html>not media</html>", ext));
            assert!(!media_signature(&header[..3], ext));
        }
        assert!(!media_signature(b"RIFF....WEBP", "wav"));
        assert!(!media_signature(b"OggS\0", "html"));
    }
    #[test]
    fn atomic_download_preserves_old_file_marks_new_and_discards_partial_output() {
        let folder =
            std::env::temp_dir().join(format!("notdiscord-transfer-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&folder).unwrap();
        let path = folder.join("media.ogg");
        let cancel = AtomicBool::new(false);
        let n = AtomicU64::new(0);
        assert!(check_size(KNOWN_LIMIT + 1, None).is_err());
        assert!(check_size(0, Some(KNOWN_LIMIT + 1)).is_err());
        assert!(check_size(5, Some(6)).is_err());
        assert!(save(&b"short"[..], &path, 6, None, &cancel, &n).is_err());
        assert!(save(&b"too long"[..], &path, 6, None, &cancel, &n).is_err());
        struct Stop<'a>(&'a AtomicBool);
        impl Read for Stop<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                buf[0] = 42;
                self.0.store(true, Ordering::Release);
                Ok(1)
            }
        }
        assert!(matches!(
            save(Stop(&cancel), &path, 0, None, &cancel, &n),
            Err(Failure::Cancelled)
        ));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        cancel.store(false, Ordering::Release);
        let data = b"OggS\0a";
        save(&data[..], &path, 6, Some(6), &cancel, &n).unwrap();
        assert_eq!(n.load(Ordering::Relaxed), 6);
        assert!(check_media(&path).is_ok());
        assert!(
            fs::read_to_string(zone_path(&path))
                .unwrap()
                .contains("ZoneId=3")
        );
        assert!(save(&b"changed"[..], &path, 0, None, &cancel, &n).is_err());
        assert_eq!(fs::read(&path).unwrap(), data);
        fs::remove_file(&path).unwrap();
        fs::remove_dir(folder).unwrap();
    }
}
