//! Bounded archive extraction to a new private staging directory. Never use general-purpose
//! recursive unpack commands for release archives: their symlink/path rules differ by OS.
use crate::{err, Result};
use flate2::read::GzDecoder;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

const MAX_EXPANDED: u64 = 800 * 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;

#[derive(Default)]
struct Tracker {
    bytes: u64,
    entries: usize,
    names: BTreeMap<String, (String, bool)>,
}
impl Tracker {
    fn register(&mut self, path: &Path, directory: bool, size: u64) -> Result<bool> {
        self.entries += 1;
        self.bytes = self
            .bytes
            .checked_add(size)
            .ok_or_else(|| err("expanded archive overflow"))?;
        if self.entries > MAX_ENTRIES || self.bytes > MAX_EXPANDED {
            return Err(err("archive exceeds extraction limits"));
        }
        let name = path
            .to_str()
            .ok_or_else(|| err("non-UTF8 archive path"))?
            .replace('\\', "/");
        let key = name.to_lowercase();
        if let Some((old, old_dir)) = self.names.get(&key) {
            if old == &name && *old_dir && directory {
                return Ok(false);
            }
            return Err(err("duplicate or case-conflicting archive entry"));
        }
        // Reject case-conflicting implied parent directories as well.
        for parent in path
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
        {
            let parent_name = parent
                .to_str()
                .ok_or_else(|| err("non-UTF8 parent"))?
                .replace('\\', "/");
            let key = parent_name.to_lowercase();
            if let Some((old, is_dir)) = self.names.get(&key) {
                if old != &parent_name || !is_dir {
                    return Err(err("conflicting archive parent"));
                }
            } else {
                self.names.insert(key, (parent_name, true));
            }
        }
        self.names.insert(key, (name, directory));
        Ok(true)
    }
}

fn windows_device(component: &str) -> bool {
    let name = component
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    matches!(
        name.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((name.starts_with("COM") || name.starts_with("LPT"))
        && matches!(
            name.get(3..),
            Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        ))
}
fn valid_component(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.len() <= 255
        && !s.ends_with(['.', ' '])
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'))
        && !windows_device(s)
}
fn safe_path(raw: &str, root: &str) -> Result<Option<PathBuf>> {
    if raw.len() > 4096 || raw.starts_with('/') || raw.starts_with('\\') {
        return Err(err("invalid archive path"));
    }
    let raw = raw.strip_suffix('/').unwrap_or(raw);
    let parts: Vec<_> = raw.split('/').collect();
    if parts.is_empty() || parts.iter().any(|p| !valid_component(p)) {
        return Err(err("invalid archive path component"));
    }
    // ditto may include AppleDouble metadata, which is not part of the installed app.
    if root == "MiLoadly.app" && parts[0] == "__MACOSX" {
        return Ok(None);
    }
    if parts[0] != root {
        return Err(err("release archive has an unexpected root directory"));
    }
    let mut path = PathBuf::new();
    for p in parts {
        path.push(p);
    }
    Ok(Some(path))
}
fn write_file(src: &mut impl Read, path: &Path, expected: u64, mode: u32) -> Result<()> {
    fs::create_dir_all(path.parent().ok_or_else(|| err("file has no parent"))?)?;
    let mut dest = File::options().create_new(true).write(true).open(path)?;
    let n = io::copy(&mut src.take(expected + 1), &mut dest)?;
    if n != expected {
        return Err(err("archive entry length mismatch"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode((mode & 0o755) | 0o600))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}
fn safe_link(path: &Path, target: &str, root: &str) -> Result<()> {
    if target.len() > 4096
        || target.starts_with('/')
        || target.starts_with('\\')
        || target.is_empty()
    {
        return Err(err("absolute or empty bundle symlink"));
    }
    let mut stack: Vec<_> = path
        .parent()
        .ok_or_else(|| err("invalid symlink path"))?
        .components()
        .map(|p| p.as_os_str().to_owned())
        .collect();
    if stack.first().and_then(|s| s.to_str()) != Some(root) {
        return Err(err("symlink is outside bundle root"));
    }
    for component in target.split('/') {
        match component {
            "." => (),
            ".." => {
                if stack.len() <= 1 {
                    return Err(err("bundle symlink escapes root"));
                }
                stack.pop();
            }
            name if valid_component(name) => stack.push(name.into()),
            _ => return Err(err("invalid bundle symlink target")),
        }
    }
    Ok(())
}
fn zip_extract(archive: &Path, destination: &Path, root: &str, allow_links: bool) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
    if zip.len() > MAX_ENTRIES {
        return Err(err("too many zip entries"));
    }
    let mut tracker = Tracker::default();
    let mut links: Vec<(PathBuf, String)> = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(rel) = safe_path(entry.name(), root)? else {
            continue;
        };
        let mode = entry.unix_mode().unwrap_or(0o644);
        let typ = mode & 0o170000;
        let link = typ == 0o120000;
        let is_dir = entry.is_dir() || typ == 0o040000;
        if !matches!(typ, 0 | 0o100000 | 0o040000 | 0o120000) || (link && is_dir) {
            return Err(err("unsupported zip entry type"));
        }
        if !tracker.register(&rel, is_dir, entry.size())? {
            continue;
        }
        let target = destination.join(&rel);
        if is_dir {
            fs::create_dir_all(&target)?;
            continue;
        }
        if link {
            if !allow_links || entry.size() > 4096 {
                return Err(err("symlink not permitted in zip"));
            }
            let mut raw = Vec::new();
            entry.by_ref().take(4097).read_to_end(&mut raw)?;
            if raw.len() as u64 != entry.size() {
                return Err(err("invalid symlink size"));
            }
            let link = String::from_utf8(raw)?;
            safe_link(&rel, &link, root)?;
            links.push((rel, link));
            continue;
        }
        let expected = entry.size();
        write_file(&mut entry, &target, expected, mode)?;
    }
    // Links may never influence the location where any ordinary archive entry is written.
    #[cfg(unix)]
    {
        for (rel, link) in &links {
            let target = destination.join(rel);
            fs::create_dir_all(
                target
                    .parent()
                    .ok_or_else(|| err("symlink parent missing"))?,
            )?;
            std::os::unix::fs::symlink(link, &target)?;
        }
        let canon = destination.join(root).canonicalize()?;
        for (rel, _) in &links {
            if !destination.join(rel).canonicalize()?.starts_with(&canon) {
                return Err(err("bundle symlink resolves outside root"));
            }
        }
    }
    #[cfg(not(unix))]
    if !links.is_empty() {
        return Err(err("unsupported archive symlinks"));
    }
    Ok(())
}
fn tar_extract(archive: &Path, destination: &Path, root: &str) -> Result<()> {
    let gz = GzDecoder::new(File::open(archive)?);
    let mut tar = tar::Archive::new(gz.take(MAX_EXPANDED + 32 * 1024 * 1024));
    let mut tracker = Tracker::default();
    for entry in tar.entries()? {
        let mut entry = entry?;
        let raw = std::str::from_utf8(&entry.path_bytes())?.to_owned();
        let rel = safe_path(&raw, root)?.ok_or_else(|| err("unexpected excluded tar entry"))?;
        let typ = entry.header().entry_type();
        if !typ.is_dir() && !typ.is_file() {
            return Err(err("link or special tar entry is not allowed"));
        }
        let size = entry.header().size()?;
        if !tracker.register(&rel, typ.is_dir(), size)? {
            continue;
        }
        let target = destination.join(rel);
        if typ.is_dir() {
            fs::create_dir_all(target)?;
        } else {
            let mode = entry.header().mode()?;
            write_file(&mut entry, &target, size, mode)?;
        }
    }
    Ok(())
}

pub fn extract(archive: &Path, destination: &Path, os: &str) -> Result<PathBuf> {
    // Caller gives a new private directory; enforce it does not already exist.
    fs::create_dir(destination)?;
    let root = if os == "macos" {
        "MiLoadly.app"
    } else {
        "MiLoadly"
    };
    match os {
        "macos" => zip_extract(archive, destination, root, true)?,
        "windows" => zip_extract(archive, destination, root, false)?,
        "linux" => tar_extract(archive, destination, root)?,
        _ => return Err(err("unsupported platform")),
    };
    let root = destination.join(root);
    if !root.is_dir() || fs::symlink_metadata(&root)?.file_type().is_symlink() {
        return Err(err("archive misses installation directory"));
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn traversal_and_windows_special_paths() {
        for name in [
            "MiLoadly/../evil",
            "/MiLoadly/a",
            "MiLoadly/x\\evil",
            "MiLoadly/app:stream",
            "MiLoadly/CON.txt",
            "MiLoadly/.. ",
            "MiLoadly/foo//x",
            "Other/a",
        ] {
            assert!(safe_path(name, "MiLoadly").is_err(), "{name}");
        }
        assert_eq!(
            safe_path("MiLoadly/engine/bin/miloadly-probe", "MiLoadly").unwrap(),
            Some(PathBuf::from("MiLoadly/engine/bin/miloadly-probe"))
        );
        assert!(safe_link(
            Path::new("MiLoadly.app/Contents/down"),
            "../../outside",
            "MiLoadly.app"
        )
        .is_err());
        assert!(safe_link(
            Path::new("MiLoadly.app/Contents/a/link"),
            "../real",
            "MiLoadly.app"
        )
        .is_ok());
    }
    #[test]
    fn duplicate_and_case_aliases() {
        let mut t = Tracker::default();
        t.register(Path::new("MiLoadly/a/File"), false, 1).unwrap();
        assert!(t.register(Path::new("MiLoadly/a/file"), false, 1).is_err());
        assert!(t.register(Path::new("MiLoadly/A/other"), false, 1).is_err());
    }
    #[test]
    fn zip_normal_and_unsafe_path() {
        let temp = tempfile::tempdir().unwrap();
        let f = temp.path().join("release.zip");
        let mut zip = zip::ZipWriter::new(File::create(&f).unwrap());
        let opt = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        zip.start_file("MiLoadly/MiLoadly.exe", opt).unwrap();
        zip.write_all(b"sample").unwrap();
        zip.finish().unwrap();
        let root = extract(&f, &temp.path().join("unpacked"), "windows").unwrap();
        assert_eq!(fs::read(root.join("MiLoadly.exe")).unwrap(), b"sample");
        let f = temp.path().join("malicious.zip");
        let mut zip = zip::ZipWriter::new(File::create(&f).unwrap());
        zip.start_file("MiLoadly/../escape", opt).unwrap();
        zip.write_all(b"escape").unwrap();
        zip.finish().unwrap();
        assert!(extract(&f, &temp.path().join("bad"), "windows").is_err());
        assert!(!temp.path().join("bad/escape").exists());
    }
    #[cfg(unix)]
    #[test]
    fn bundle_links_are_relative_and_resolve_inside_bundle() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let f = temp.path().join("release.zip");
        let mut zip = zip::ZipWriter::new(File::create(&f).unwrap());
        let opts = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        zip.start_file("MiLoadly.app/Contents/Frameworks/real", opts)
            .unwrap();
        zip.write_all(b"fixture").unwrap();
        zip.add_symlink(
            "MiLoadly.app/Contents/Resources/link",
            "../Frameworks/real",
            opts,
        )
        .unwrap();
        zip.finish().unwrap();
        let root = extract(&f, &temp.path().join("safe"), "macos").unwrap();
        assert_eq!(
            fs::read(root.join("Contents/Resources/link")).unwrap(),
            b"fixture"
        );
        assert_ne!(
            fs::metadata(root.join("Contents/Resources/link"))
                .unwrap()
                .permissions()
                .mode()
                & 0o100,
            0
        );
        let f = temp.path().join("escape.zip");
        let mut zip = zip::ZipWriter::new(File::create(&f).unwrap());
        zip.add_symlink("MiLoadly.app/Contents/link", "../../outside", opts)
            .unwrap();
        zip.finish().unwrap();
        assert!(extract(&f, &temp.path().join("bad"), "macos").is_err());
    }
    #[test]
    fn symlink_rejected_in_windows_and_tar() {
        let temp = tempfile::tempdir().unwrap();
        let f = temp.path().join("release.zip");
        let mut zip = zip::ZipWriter::new(File::create(&f).unwrap());
        zip.add_symlink(
            "MiLoadly/link",
            "../../outside",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.finish().unwrap();
        assert!(extract(&f, &temp.path().join("bad"), "windows").is_err());
        let f = temp.path().join("release.tar.gz");
        let gzip =
            flate2::write::GzEncoder::new(File::create(&f).unwrap(), flate2::Compression::fast());
        let mut archive = tar::Builder::new(gzip);
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        h.set_mode(0o755);
        h.set_link_name("../../outside").unwrap();
        h.set_cksum();
        archive
            .append_data(&mut h, "MiLoadly/link", &[][..])
            .unwrap();
        let gzip = archive.into_inner().unwrap();
        gzip.finish().unwrap();
        assert!(extract(&f, &temp.path().join("badtar"), "linux").is_err());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn actual_mac_release_archive_when_supplied() {
        let Ok(path) = std::env::var("MILOADLY_TEST_ARCHIVE") else {
            return;
        };
        let temp = tempfile::tempdir().unwrap();
        let app = extract(
            std::path::Path::new(&path),
            &temp.path().join("unpacked"),
            "macos",
        )
        .unwrap();
        assert!(app.join("Contents/Resources/backend/miloadly").is_file());
        let status = std::process::Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(app)
            .status()
            .unwrap();
        assert!(status.success());
    }
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn actual_portable_release_archive_when_supplied() {
        let Ok(path) = std::env::var("MILOADLY_TEST_ARCHIVE") else {
            return;
        };
        let temp = tempfile::tempdir().unwrap();
        let root = extract(
            std::path::Path::new(&path),
            &temp.path().join("unpacked"),
            std::env::consts::OS,
        )
        .unwrap();
        let ext = std::env::consts::EXE_SUFFIX;
        assert_eq!(
            std::fs::read_to_string(root.join(".miloadly-install"))
                .unwrap()
                .trim(),
            "MiLoadly"
        );
        assert!(root.join(format!("MiLoadly{ext}")).is_file());
        assert!(root.join(format!("backend/miloadly{ext}")).is_file());
        assert!(root
            .join(format!("backend/miloadly-updater{ext}"))
            .is_file());
        assert!(root
            .join(format!("backend/engine/bin/miloadly-probe{ext}"))
            .is_file());
    }
}
