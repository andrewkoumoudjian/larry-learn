//! The pinned PDFium binary: where it comes from, how it is verified, how it is installed.
//!
//! PDFium is never linked and never bundled. It is one shared library, downloaded on first use into
//! the app data directory (the same on-demand story as opencode-rune's office and browser engines),
//! checked against the SHA-256 that `firecrawl-pdfium`'s `pdfium.lock.json` pins, and extracted from
//! the upstream archive. Nothing here touches the network at build time.
//!
//! Every request goes through [`net_trust::agent_config`], so a network that inspects TLS with a
//! company root in the system store works, and `scripts/guardrails/net-trust.mjs` stays green.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// The upstream release `firecrawl-pdfium` 0.1 pins (bblanchon/pdfium-binaries, `chromium/7988`).
pub const RELEASE: &str = "chromium/7988";

/// The file name the library has inside the archive and on disk.
pub const LIBRARY: &str = "libpdfium.so";

/// The archive member that holds the library.
const MEMBER: &str = "lib/libpdfium.so";

/// The archive's SHA-256, as `pdfium.lock.json` records it for `linux-x64`.
const SHA256: &str = "7358c15e26a746cd67854887ea11b3b807c436056788eee9294fb972b8f8e0be";

/// The archive's size in bytes, so a truncated download fails before it is unpacked.
const BYTES: u64 = 3_675_602;

/// How long the whole download may take.
const TIMEOUT: Duration = Duration::from_secs(180);

/// The archive for this platform, when a pinned one exists.
pub fn asset() -> Result<&'static str> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Ok("pdfium-linux-x64.tgz")
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        Ok("pdfium-linux-arm64.tgz")
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Ok("pdfium-mac-arm64.tgz")
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Ok("pdfium-mac-x64.tgz")
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Ok("pdfium-win-x64.tgz")
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64"),
    )))]
    {
        Err(Error::Model(format!(
            "no pinned PDFium binary for {}-{}: set PDFIUM_LIB_PATH to a system library",
            std::env::consts::OS,
            std::env::consts::ARCH
        )))
    }
}

/// The library's path under `dir`, whether or not it exists.
pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(LIBRARY)
}

/// The library under `dir`, when it is already installed.
pub fn installed(dir: &Path) -> Option<PathBuf> {
    let path = path_in(dir);
    path.is_file().then_some(path)
}

/// Install the pinned library into `dir` if it is not there, and return its path.
pub fn ensure(dir: &Path) -> Result<PathBuf> {
    if let Some(path) = installed(dir) {
        return Ok(path);
    }
    let bytes = fetch()?;
    install(&bytes, dir)
}

/// Verify and unpack an archive into `dir`. Split out so the install can be exercised offline.
pub fn install(archive: &[u8], dir: &Path) -> Result<PathBuf> {
    if archive.len() as u64 != BYTES {
        return Err(Error::Model(format!(
            "pdfium {RELEASE}: expected {BYTES} bytes, got {}",
            archive.len()
        )));
    }
    let mut hasher = Sha256::new();
    hasher.update(archive);
    let digest = format!("{:x}", hasher.finalize());
    if digest != SHA256 {
        return Err(Error::Model(format!(
            "pdfium {RELEASE}: sha256 {digest} does not match the pinned {SHA256}"
        )));
    }
    std::fs::create_dir_all(dir).map_err(|error| Error::io(dir, error))?;
    let mut decoder = flate2::read::GzDecoder::new(archive);
    let mut tar = Vec::new();
    decoder
        .read_to_end(&mut tar)
        .map_err(|error| Error::Model(format!("pdfium {RELEASE}: {error}")))?;
    let library = member(&tar, MEMBER)
        .or_else(|| member(&tar, LIBRARY))
        .ok_or_else(|| Error::Model(format!("pdfium {RELEASE}: {MEMBER} is not in the archive")))?;
    let target = path_in(dir);
    let staging = dir.join(format!(".{LIBRARY}.part"));
    std::fs::write(&staging, library).map_err(|error| Error::io(&staging, error))?;
    std::fs::rename(&staging, &target).map_err(|error| Error::io(&target, error))?;
    Ok(target)
}

/// One file's bytes out of an uncompressed ustar archive.
///
/// The archive is the pinned, checksummed one above, and its members are flat (`lib/libpdfium.so`),
/// so a full tar parser would be a dependency for one read of one file.
fn member<'a>(tar: &'a [u8], want: &str) -> Option<&'a [u8]> {
    let mut offset = 0usize;
    while offset + 512 <= tar.len() {
        let header = &tar[offset..offset + 512];
        if header.iter().all(|byte| *byte == 0) {
            break;
        }
        let name = field(&header[0..100]);
        let size = octal(&header[124..136])?;
        let data = offset + 512;
        let end = data.checked_add(size)?;
        if end > tar.len() {
            break;
        }
        if name == want || name.ends_with(want) {
            return Some(&tar[data..end]);
        }
        // Members are padded to a 512-byte boundary.
        offset = end.div_ceil(512) * 512;
    }
    None
}

/// A NUL-terminated header field as text.
fn field(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

/// A header's octal size field.
fn octal(bytes: &[u8]) -> Option<usize> {
    let text = field(bytes);
    let text = text.trim_start_matches('0');
    if text.is_empty() {
        return Some(0);
    }
    usize::from_str_radix(text, 8).ok()
}

/// Download the pinned archive.
fn fetch() -> Result<Vec<u8>> {
    let asset = asset()?;
    let url = format!(
        "https://github.com/bblanchon/pdfium-binaries/releases/download/{RELEASE}/{asset}"
    );
    let agent: ureq::Agent = net_trust::agent_config()
        .https_only(true)
        .timeout_global(Some(TIMEOUT))
        .build()
        .into();
    let mut response = agent
        .get(&url)
        .header("User-Agent", "larry-learn-kb/0.1")
        .call()
        .map_err(|error| Error::Model(format!("{url}: {error}")))?;
    response
        .body_mut()
        .with_config()
        .limit(BYTES + 1)
        .read_to_vec()
        .map_err(|error| Error::Model(format!("{url}: {error}")))
}
