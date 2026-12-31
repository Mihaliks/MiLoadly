use crate::{err, Result};
use reqwest::{
    blocking::{Client, Response},
    redirect::Policy,
    Url,
};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Duration,
};

const API: &str = "https://api.github.com/repos/Mihaliks/MiLoadly/releases/latest";
const REPO: &str = "https://github.com/Mihaliks/MiLoadly";
const META_MAX: u64 = 2 * 1024 * 1024;
const CHECKSUM_MAX: u64 = 8192;
pub const DOWNLOAD_MAX: u64 = 300 * 1024 * 1024;

#[derive(Deserialize, Debug)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize, Debug, Clone)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}
#[derive(Debug, Serialize)]
pub struct Offer {
    pub version: String,
    pub tag: String,
    pub asset_name: String,
    pub bytes: u64,
    pub sha256: String,
    pub release_url: String,
    #[serde(skip)]
    download_url: String,
}

pub fn version(raw: &str) -> Result<Version> {
    if raw.len() > 80 {
        return Err(err("version is too long"));
    }
    Ok(Version::parse(raw.strip_prefix('v').unwrap_or(raw))?)
}

fn platform(os: &str, arch: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let arch = match arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return None,
    };
    match os {
        "macos" => Some(("macos", arch, "zip")),
        "windows" => Some(("windows", arch, "zip")),
        "linux" => Some(("linux", arch, "tar.gz")),
        _ => None,
    }
}
fn asset_name(v: &Version, os: &str, arch: &str) -> Option<String> {
    let (os, arch, ext) = platform(os, arch)?;
    // Build metadata is not used in release tags/assets (avoids multiple names for one version).
    if !v.build.is_empty() || !v.pre.is_empty() {
        return None;
    }
    Some(format!("MiLoadly-{v}-{os}-{arch}.{ext}"))
}
fn canonical_download(tag: &str, filename: &str) -> String {
    format!("{REPO}/releases/download/{tag}/{filename}")
}
fn valid_url(url: &Url, hosts: &[&str]) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str().map(|h| hosts.contains(&h)).unwrap_or(false)
}
fn asset_client(timeout: Duration) -> Result<Client> {
    Ok(Client::builder()
        .user_agent("MiLoadly-Updater/1.0")
        .connect_timeout(Duration::from_secs(8))
        .timeout(timeout)
        .redirect(Policy::custom(|attempt| {
            let permitted = [
                "github.com",
                "release-assets.githubusercontent.com",
                "objects.githubusercontent.com",
                "github-releases.githubusercontent.com",
            ];
            if attempt.previous().len() >= 5 || !valid_url(attempt.url(), &permitted) {
                attempt.error("untrusted GitHub release redirect")
            } else {
                attempt.follow()
            }
        }))
        .build()?)
}
fn bounded_bytes(mut response: Response, max: u64) -> Result<Vec<u8>> {
    if response.content_length().is_some_and(|n| n > max) {
        return Err(err("response exceeds limit"));
    }
    let mut output = Vec::new();
    response.by_ref().take(max + 1).read_to_end(&mut output)?;
    if output.len() as u64 > max {
        return Err(err("response exceeds limit"));
    }
    Ok(output)
}
fn digest_string(raw: &str) -> Option<String> {
    let s = raw.strip_prefix("sha256:")?;
    if s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()) {
        Some(s.to_ascii_lowercase())
    } else {
        None
    }
}
fn checked_asset<'a>(release: &'a Release, name: &str, max: u64) -> Result<Option<&'a Asset>> {
    let assets: Vec<_> = release.assets.iter().filter(|a| a.name == name).collect();
    if assets.len() > 1 {
        return Err(err("ambiguous release assets"));
    }
    if let Some(a) = assets.first() {
        if a.size == 0
            || a.size > max
            || a.browser_download_url != canonical_download(&release.tag_name, name)
        {
            return Err(err("invalid release asset size or URL"));
        }
        Ok(Some(*a))
    } else {
        Ok(None)
    }
}
fn parse_checksum(bytes: &[u8], filename: &str) -> Result<String> {
    let text = std::str::from_utf8(bytes)?;
    let mut lines = text.lines().filter(|x| !x.trim().is_empty());
    let line = lines.next().ok_or_else(|| err("empty checksum file"))?;
    if lines.next().is_some() {
        return Err(err("checksum must contain exactly one entry"));
    }
    let (hash, rest) = line
        .split_once(char::is_whitespace)
        .ok_or_else(|| err("invalid checksum entry"))?;
    if rest
        .trim_start()
        .strip_prefix('*')
        .unwrap_or(rest.trim_start())
        != filename
    {
        return Err(err("checksum filename mismatch"));
    }
    digest_string(&format!("sha256:{hash}")).ok_or_else(|| err("invalid SHA-256"))
}
fn offer_from_release(
    release: Release,
    current: &Version,
    os: &str,
    arch: &str,
    checksum: impl FnOnce(&Asset) -> Result<Vec<u8>>,
) -> Result<Option<Offer>> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let v = version(&release.tag_name)?;
    if !v.pre.is_empty() || !v.build.is_empty() || v <= *current {
        return Ok(None);
    }
    if release.tag_name != v.to_string() && release.tag_name != format!("v{v}") {
        return Err(err("unexpected release tag format"));
    }
    let Some(name) = asset_name(&v, os, arch) else {
        return Ok(None);
    };
    let Some(asset) = checked_asset(&release, &name, DOWNLOAD_MAX)? else {
        return Ok(None);
    };
    let digest = match asset.digest.as_deref() {
        Some(raw) => digest_string(raw).ok_or_else(|| err("invalid release asset digest"))?,
        None => {
            let checksum_name = format!("{name}.sha256");
            let Some(sidecar) = checked_asset(&release, &checksum_name, CHECKSUM_MAX)? else {
                return Ok(None);
            };
            let bytes = checksum(sidecar)?;
            if bytes.len() as u64 != sidecar.size {
                return Err(err("checksum asset size mismatch"));
            }
            if let Some(raw) = sidecar.digest.as_deref() {
                let expected =
                    digest_string(raw).ok_or_else(|| err("invalid checksum asset digest"))?;
                if hex::encode(Sha256::digest(&bytes)) != expected {
                    return Err(err("checksum asset digest mismatch"));
                }
            }
            parse_checksum(&bytes, &name)?
        }
    };
    Ok(Some(Offer {
        version: v.to_string(),
        tag: release.tag_name.clone(),
        asset_name: name,
        bytes: asset.size,
        sha256: digest,
        release_url: format!("{REPO}/releases/tag/{}", release.tag_name),
        download_url: asset.browser_download_url.clone(),
    }))
}

pub fn available(current: &Version) -> Result<Option<Offer>> {
    let client = Client::builder()
        .user_agent("MiLoadly-Updater/1.0")
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(12))
        .redirect(Policy::none())
        .build()?;
    let response = client
        .get(API)
        .header("Accept", "application/vnd.github+json")
        .send()?;
    if response.status().as_u16() == 404 {
        return Ok(None);
    }
    let raw = bounded_bytes(response.error_for_status()?, META_MAX)?;
    let release: Release = serde_json::from_slice(&raw)?;
    offer_from_release(
        release,
        current,
        std::env::consts::OS,
        std::env::consts::ARCH,
        |sidecar| {
            let response = asset_client(Duration::from_secs(15))?
                .get(&sidecar.browser_download_url)
                .send()?
                .error_for_status()?;
            bounded_bytes(response, CHECKSUM_MAX)
        },
    )
}

pub fn download(offer: &Offer, destination: &Path) -> Result<()> {
    if offer.download_url != canonical_download(&offer.tag, &offer.asset_name)
        || offer.bytes > DOWNLOAD_MAX
        || offer.bytes == 0
    {
        return Err(err("invalid download offer"));
    }
    let response = asset_client(Duration::from_secs(300))?
        .get(&offer.download_url)
        .send()?
        .error_for_status()?;
    if response.content_length().is_some_and(|n| n != offer.bytes) {
        return Err(err("download size does not match release"));
    }
    let mut f = File::options()
        .write(true)
        .create_new(true)
        .open(destination)?;
    copy_verify(response, &mut f, offer.bytes, &offer.sha256)?;
    f.sync_all()?;
    Ok(())
}

fn copy_verify(
    mut reader: impl Read,
    mut writer: impl Write,
    expected_size: u64,
    expected_hash: &str,
) -> Result<()> {
    let mut hash = Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 65536];
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total = total
            .checked_add(n as u64)
            .ok_or_else(|| err("download overflow"))?;
        if total > expected_size || total > DOWNLOAD_MAX {
            return Err(err("oversized download"));
        }
        hash.update(&buffer[..n]);
        writer.write_all(&buffer[..n])?;
    }
    if total != expected_size || hex::encode(hash.finalize()) != expected_hash {
        return Err(err("download SHA-256 or size mismatch"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mocked(v: &str, name: &str) -> Release {
        Release {
            tag_name: v.to_owned(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: name.to_owned(),
                size: 3,
                browser_download_url: canonical_download(v, name),
                digest: Some(format!("sha256:{}", hex::encode(Sha256::digest(b"abc")))),
            }],
        }
    }
    #[test]
    fn versions_and_exact_platform() {
        let name = "MiLoadly-0.4.0-macos-arm64.zip";
        assert!(offer_from_release(
            mocked("v0.4.0", name),
            &version("0.4.0-rc1").unwrap(),
            "macos",
            "aarch64",
            |_| unreachable!()
        )
        .unwrap()
        .is_some());
        assert!(offer_from_release(
            mocked("v0.4.0", name),
            &version("0.4.0").unwrap(),
            "macos",
            "aarch64",
            |_| unreachable!()
        )
        .unwrap()
        .is_none());
        assert!(offer_from_release(
            mocked("v0.4.0", name),
            &version("0.3.0").unwrap(),
            "windows",
            "x86_64",
            |_| unreachable!()
        )
        .unwrap()
        .is_none());
        let mut r = mocked("v0.4.0", name);
        r.prerelease = true;
        assert!(offer_from_release(
            r,
            &version("0.3.0").unwrap(),
            "macos",
            "aarch64",
            |_| unreachable!()
        )
        .unwrap()
        .is_none());
    }
    #[test]
    fn untrusted_or_duplicate_assets_rejected() {
        let name = "MiLoadly-0.4.0-macos-arm64.zip";
        let mut r = mocked("v0.4.0", name);
        r.assets[0].browser_download_url = "https://evil.example/asset".to_owned();
        assert!(offer_from_release(
            r,
            &version("0.3.0").unwrap(),
            "macos",
            "aarch64",
            |_| unreachable!()
        )
        .is_err());
        let mut r = mocked("v0.4.0", name);
        r.assets.push(r.assets[0].clone());
        assert!(offer_from_release(
            r,
            &version("0.3.0").unwrap(),
            "macos",
            "aarch64",
            |_| unreachable!()
        )
        .is_err());
    }
    #[test]
    fn sidecar_and_copy_verification() {
        let name = "MiLoadly-0.4.0-linux-x64.tar.gz";
        let hash = hex::encode(Sha256::digest(b"abc"));
        let checksum = format!("{hash}  {name}\n").into_bytes();
        let mut r = mocked("v0.4.0", name);
        r.assets[0].digest = None;
        let n = format!("{name}.sha256");
        r.assets.push(Asset {
            name: n.clone(),
            size: checksum.len() as u64,
            browser_download_url: canonical_download("v0.4.0", &n),
            digest: None,
        });
        assert_eq!(
            offer_from_release(r, &version("0.3.0").unwrap(), "linux", "x86_64", |_| Ok(
                checksum.clone()
            ))
            .unwrap()
            .unwrap()
            .sha256,
            hash
        );
        assert!(parse_checksum(format!("{hash}  another-file\n").as_bytes(), name).is_err());
        let mut output = Vec::new();
        copy_verify(&b"abc"[..], &mut output, 3, &hash).unwrap();
        assert_eq!(output, b"abc");
        assert!(copy_verify(&b"xyz"[..], Vec::new(), 3, &hash).is_err());
        assert!(copy_verify(&b"abcde"[..], Vec::new(), 3, &hash).is_err());
    }
}
