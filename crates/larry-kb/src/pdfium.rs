//! The pinned PDFium binary: where it comes from, how it is verified, how it is installed.
//!
//! PDFium is never linked and never bundled. It is one shared library, downloaded on first use into
//! the app data directory (the same on-demand story as opencode-rune's office and browser engines),
//! checked against the SHA-256 that `firecrawl-pdfium`'s `pdfium.lock.json` pins, and extracted from
//! the upstream archive. Nothing here touches the network at build time.
//!
//! Both the pin and the library's name are per platform: `libpdfium.dylib` on macOS,
//! `libpdfium.so` on Linux, `pdfium.dll` on Windows — exactly what
//! [`firecrawl_pdfium::platform_library_name`] answers, and so what
//! `Pdfium::load_from_directory(dir)` looks for under `dir`.
//!
//! Every request goes through [`net_trust::agent_config`], so a network that inspects TLS with a
//! company root in the system store works, and `scripts/guardrails/net-trust.mjs` stays green.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// The upstream release `firecrawl-pdfium` 0.1 pins (bblanchon/pdfium-binaries, `chromium/7988`).
pub const RELEASE: &str = "chromium/7988";

/// The library's file name on this platform: the one `Pdfium::load_from_directory` looks for.
#[cfg(target_os = "macos")]
pub const LIBRARY: &str = "libpdfium.dylib";
/// The library's file name on this platform: the one `Pdfium::load_from_directory` looks for.
#[cfg(target_os = "windows")]
pub const LIBRARY: &str = "pdfium.dll";
/// The library's file name on this platform: the one `Pdfium::load_from_directory` looks for.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const LIBRARY: &str = "libpdfium.so";

/// The largest archive accepted. The pinned archives are 3.3–3.8 MiB and their sizes differ per
/// platform, so this is a sanity cap on a truncated or hostile download, not an exact count.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// How long the whole download may take.
const TIMEOUT: Duration = Duration::from_secs(180);

/// Serializes [`ensure`]: two threads that need PDFium at once must not both download it.
static INSTALL: Mutex<()> = Mutex::new(());

/// What `pdfium.lock.json` records for one platform.
struct Pin {
    /// The release asset's file name.
    asset: &'static str,
    /// The archive member that holds the library.
    member: &'static str,
    /// The archive's SHA-256.
    sha256: &'static str,
}

/// The pin for this platform, when `pdfium.lock.json` has one.
fn pin() -> Option<Pin> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Some(Pin {
            asset: "pdfium-mac-arm64.tgz",
            member: "lib/libpdfium.dylib",
            sha256: "2229b8a6ffa0fb1634aa78886ed5425a10a8a0bd01762f7f0c9244081d86a921",
        })
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        Some(Pin {
            asset: "pdfium-mac-x64.tgz",
            member: "lib/libpdfium.dylib",
            sha256: "172d9b7b0fa805235c785be333c046ff95c4aa38b3538ddc2d9d21ecc99681ca",
        })
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Some(Pin {
            asset: "pdfium-linux-x64.tgz",
            member: "lib/libpdfium.so",
            sha256: "7358c15e26a746cd67854887ea11b3b807c436056788eee9294fb972b8f8e0be",
        })
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        Some(Pin {
            asset: "pdfium-linux-arm64.tgz",
            member: "lib/libpdfium.so",
            sha256: "a2926203456881efa8feca7e0e409de78a4471b9b72e62a74c820faebb3e4551",
        })
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some(Pin {
            asset: "pdfium-win-x64.tgz",
            member: "bin/pdfium.dll",
            sha256: "654daf488d9357d2787cec439d0dbdb93d7e180e2cb28e5f1d41c66d2645daec",
        })
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        // Not in `firecrawl-pdfium`'s `pdfium.lock.json`, but the crate's `platform_slug` names
        // `win-arm64` and the asset is in the same release. This digest was computed from the
        // pinned `chromium/7988` asset itself (3,553,433 bytes), not copied from a table.
        Some(Pin {
            asset: "pdfium-win-arm64.tgz",
            member: "bin/pdfium.dll",
            sha256: "67126c99b70df7ff4ff960325fc76a24bbba6b450980bc72f1122070b2462c96",
        })
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
    )))]
    {
        None
    }
}

/// The archive for this platform, when a pinned one exists.
pub fn asset() -> Result<&'static str> {
    pin().map(|pin| pin.asset).ok_or_else(unsupported)
}

/// No pinned binary for the platform this build runs on.
fn unsupported() -> Error {
    Error::Model(format!(
        "no pinned PDFium binary for {}-{}: set PDFIUM_LIB_PATH to a system library",
        std::env::consts::OS,
        std::env::consts::ARCH
    ))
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
///
/// One installer at a time: a second thread that asks while the first is fetching waits, then finds
/// the library already in place instead of downloading it again.
pub fn ensure(dir: &Path) -> Result<PathBuf> {
    if let Some(path) = installed(dir) {
        return Ok(path);
    }
    let _install = INSTALL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(path) = installed(dir) {
        return Ok(path);
    }
    let bytes = fetch()?;
    install(&bytes, dir)
}

/// Verify and unpack an archive into `dir`. Split out so the install can be exercised offline.
///
/// The library is written to a temporary file in `dir` and then renamed into place, so a reader in
/// another thread — or another process — sees either no library or a whole one, never a file still
/// being written that `dlopen` would take half of.
pub fn install(archive: &[u8], dir: &Path) -> Result<PathBuf> {
    let pin = pin().ok_or_else(unsupported)?;
    if archive.len() as u64 > MAX_BYTES {
        return Err(Error::Model(format!(
            "pdfium {RELEASE}: {} bytes is over the {MAX_BYTES}-byte cap",
            archive.len()
        )));
    }
    let mut hasher = Sha256::new();
    hasher.update(archive);
    let digest = format!("{:x}", hasher.finalize());
    if digest != pin.sha256 {
        return Err(Error::Model(format!(
            "pdfium {RELEASE}: sha256 {digest} does not match the pinned {}",
            pin.sha256
        )));
    }
    std::fs::create_dir_all(dir).map_err(|error| Error::io(dir, error))?;
    let mut decoder = flate2::read::GzDecoder::new(archive);
    let mut tar = Vec::new();
    decoder
        .read_to_end(&mut tar)
        .map_err(|error| Error::Model(format!("pdfium {RELEASE}: {error}")))?;
    let library = member(&tar, pin.member)
        .or_else(|| member(&tar, LIBRARY))
        .ok_or_else(|| {
            Error::Model(format!(
                "pdfium {RELEASE}: {} is not in the archive",
                pin.member
            ))
        })?;
    let target = path_in(dir);
    let staging = staging(dir);
    std::fs::write(&staging, library).map_err(|error| Error::io(&staging, error))?;
    // A tar member carries no mode through this unpack (`std::fs::write` creates 0644), and `dlopen`
    // refuses a shared library without the execute bit: set it on the staging file, so the rename
    // publishes a library that is both whole and loadable.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&staging, mode).map_err(|error| Error::io(&staging, error))?;
    }
    std::fs::rename(&staging, &target).map_err(|error| {
        let _stale = std::fs::remove_file(&staging);
        Error::io(&target, error)
    })?;
    Ok(target)
}

/// A temporary name beside the library: unique to this process and call, so a leftover from a
/// killed install is never written over and the rename only ever publishes a whole library.
fn staging(dir: &Path) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let call = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    dir.join(format!(".{LIBRARY}.{}.{call}.part", std::process::id()))
}

/// One file's bytes out of an uncompressed ustar archive.
///
/// The archive is the pinned, checksummed one above, and its members are flat (`lib/libpdfium.so`,
/// `bin/pdfium.dll`), so a full tar parser would be a dependency for one read of one file.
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
        .limit(MAX_BYTES + 1)
        .read_to_vec()
        .map_err(|error| Error::Model(format!("{url}: {error}")))
}
