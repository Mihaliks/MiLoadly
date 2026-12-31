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

const RELEASES_API: &str = "https://api.github.com/repos/Mihaliks/MiLoadly/releases";
const RELEASES_PER_PAGE: usize = 50;
const RELEASES_MAX_PAGES: usize = 4;
const REPO: &str = "https://github.com/Mihaliks/MiLoadly";
const POLICY_BASE: &str = "https://services.mihaliks.ru/api/v1/policy/miloadly";
const META_MAX: u64 = 2 * 1024 * 1024;
const CHECKSUM_MAX: u64 = 8192;
const POLICY_MAX: u64 = 16 * 1024;
pub const DOWNLOAD_MAX: u64 = 300 * 1024 * 1024;

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
struct UpdatePolicy {
    version: String,
    #[serde(default)]
    minimum: String,
}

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
    pub mandatory: bool,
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
fn policy_platform(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => Some("macos-arm64"),
        ("macos", "x86_64") => Some("macos-x64"),
        ("windows", "x86_64") => Some("windows-x64"),
        ("linux", "x86_64") => Some("linux-x64"),
        _ => None,
    }
}
fn policy_url(os: &str, arch: &str) -> Option<String> {
    policy_platform(os, arch).map(|platform| format!("{POLICY_BASE}/{platform}"))
}
fn parse_policy(bytes: &[u8]) -> Option<UpdatePolicy> {
    if bytes.len() as u64 > POLICY_MAX {
        return None;
    }
    let policy: UpdatePolicy = serde_json::from_slice(bytes).ok()?;
    let offered = version(policy.version.trim()).ok()?;
    if !offered.build.is_empty() {
        return None;
    }
    let minimum = policy.minimum.trim();
    if !minimum.is_empty() && !version(minimum).ok()?.build.is_empty() {
        return None;
    }
    Some(policy)
}
// A policy can only make an update mandatory when it confirms the exact GitHub offer and the
// installed version is older than a non-empty minimum that the offer satisfies.
fn is_mandatory(current: &Version, offer: &Offer, policy: &UpdatePolicy) -> bool {
    let Ok(offered) = version(&offer.version) else {
        return false;
    };
    let Ok(policy_version) = version(policy.version.trim()) else {
        return false;
    };
    if !offered.build.is_empty()
        || !policy_version.build.is_empty()
        || offered != policy_version
    {
        return false;
    }
    let minimum_text = policy.minimum.trim();
    if minimum_text.is_empty() {
        return false;
    }
    let Ok(minimum) = version(minimum_text) else {
        return false;
    };
    if !minimum.build.is_empty() {
        return false;
    }
    current.cmp_precedence(&minimum).is_lt() && minimum.cmp_precedence(&offered).is_le()
}
fn apply_policy(offer: Option<Offer>, current: &Version, policy: Option<UpdatePolicy>) -> Option<Offer> {
    offer.map(|mut offer| {
        if let Some(policy) = policy.as_ref() {
            offer.mandatory = is_mandatory(current, &offer, policy);
        }
        offer
    })
}
fn asset_name(v: &Version, os: &str, arch: &str) -> Option<String> {
    let (os, arch, ext) = platform(os, arch)?;
    // Build metadata is not used in release tags/assets (avoids multiple names for one version).
    if !v.build.is_empty() {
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
// Only published versions that agree with GitHub's prerelease flag are eligible.
// A stable install never crosses to a prerelease. A prerelease install can move to a
// newer version on the same first-identifier channel (e.g. beta.1 -> beta.2) or stable.
fn eligible_version(release: &Release, current: &Version) -> Option<Version> {
    if release.draft {
        return None;
    }
    let v = version(&release.tag_name).ok()?;
    if !v.build.is_empty()
        || !v.cmp_precedence(current).is_gt()
        || (release.tag_name != v.to_string() && release.tag_name != format!("v{v}"))
        || release.prerelease != !v.pre.is_empty()
    {
        return None;
    }
    if !v.pre.is_empty() {
        let current_channel = current.pre.as_str().split('.').next();
        let offered_channel = v.pre.as_str().split('.').next();
        if current.pre.is_empty() || current_channel != offered_channel {
            return None;
        }
    }
    Some(v)
}

fn offer_from_release(
    release: Release,
    current: &Version,
    os: &str,
    arch: &str,
    checksum: impl FnOnce(&Asset) -> Result<Vec<u8>>,
) -> Result<Option<Offer>> {
    let Some(v) = eligible_version(&release, current) else {
        return Ok(None);
    };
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
        mandatory: false,
        download_url: asset.browser_download_url.clone(),
    }))
}

// The listing is unordered with respect to SemVer; choose the newest eligible version that
// actually contains the correct platform asset. Confirmation selects precisely the accepted
// version, even if a newer one has appeared since the prompt. No fallback is allowed on apply.
fn select_offer(
    releases: Vec<Release>,
    current: &Version,
    confirmed: Option<&Version>,
    os: &str,
    arch: &str,
    mut checksum: impl FnMut(&Asset) -> Result<Vec<u8>>,
) -> Result<Option<Offer>> {
    let mut eligible: Vec<_> = releases
        .into_iter()
        .filter_map(|release| {
            let v = eligible_version(&release, current)?;
            if confirmed.is_some_and(|expected| v != *expected) {
                return None;
            }
            Some((v, release))
        })
        .collect();
    eligible.sort_by(|(a, _), (b, _)| b.cmp_precedence(a));
    // Both `v1.2.3` and `1.2.3` may coexist as tags; refuse ambiguous version identities.
    if eligible.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(err("ambiguous published release version"));
    }
    for (_, release) in eligible {
        if let Some(offer) = offer_from_release(release, current, os, arch, &mut checksum)? {
            return Ok(Some(offer));
        }
    }
    Ok(None)
}

fn published_releases() -> Result<Vec<Release>> {
    let client = Client::builder()
        .user_agent("MiLoadly-Updater/1.0")
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(12))
        .redirect(Policy::none())
        .build()?;
    let mut releases = Vec::new();
    // Only request bounded pages of this exact, fixed GitHub endpoint. Never follow Link
    // headers or arbitrary URLs supplied by a response.
    for page in 1..=RELEASES_MAX_PAGES {
        let response = client
            .get(RELEASES_API)
            .query(&[("per_page", RELEASES_PER_PAGE), ("page", page)])
            .header("Accept", "application/vnd.github+json")
            .send()?;
        if response.status().as_u16() == 404 {
            return Ok(Vec::new());
        }
        let raw = bounded_bytes(response.error_for_status()?, META_MAX)?;
        let mut batch: Vec<Release> = serde_json::from_slice(&raw)?;
        if batch.len() > RELEASES_PER_PAGE {
            return Err(err("release listing exceeds page limit"));
        }
        let last = batch.len() < RELEASES_PER_PAGE;
        releases.append(&mut batch);
        if last {
            break;
        }
    }
    Ok(releases)
}

fn lookup(current: &Version, confirmed: Option<&Version>) -> Result<Option<Offer>> {
    select_offer(
        published_releases()?,
        current,
        confirmed,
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

fn fetch_policy(os: &str, arch: &str) -> Option<UpdatePolicy> {
    let url = policy_url(os, arch)?;
    let client = Client::builder()
        .user_agent("MiLoadly-Updater/1.0")
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(8))
        .redirect(Policy::none())
        .build()
        .ok()?;
    let response = client.get(url).send().ok()?.error_for_status().ok()?;
    let bytes = bounded_bytes(response, POLICY_MAX).ok()?;
    parse_policy(&bytes)
}

pub fn available(current: &Version) -> Result<Option<Offer>> {
    let offer = lookup(current, None)?;
    if offer.is_none() {
        return Ok(None);
    }
    // Policy outages or malformed responses leave the ordinary GitHub update behavior intact.
    let policy = fetch_policy(std::env::consts::OS, std::env::consts::ARCH);
    Ok(apply_policy(offer, current, policy))
}

pub fn confirmed(current: &Version, offered: &Version) -> Result<Option<Offer>> {
    lookup(current, Some(offered))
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
            prerelease: !version(v).unwrap().pre.is_empty(),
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
    fn mac_release(tag: &str) -> Release {
        let v = version(tag).unwrap();
        mocked(tag, &asset_name(&v, "macos", "aarch64").unwrap())
    }
    #[test]
    fn prerelease_channels_and_stable_upgrade() {
        let current = version("0.5.0-beta.1").unwrap();
        let choices = vec![
            mac_release("v0.5.0-beta.2"),
            mac_release("v0.6.0-alpha.1"),
            mac_release("v0.6.0-rc.3"),
            mac_release("v0.4.0"),
            mac_release("v0.5.0-beta.1"),
        ];
        let offer = select_offer(
            choices,
            &current,
            None,
            "macos",
            "aarch64",
            |_| unreachable!(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(offer.version, "0.5.0-beta.2");
        assert_eq!(offer.asset_name, "MiLoadly-0.5.0-beta.2-macos-arm64.zip");
        let choices = vec![mac_release("v0.5.0"), mac_release("v0.5.0-beta.3")];
        assert_eq!(
            select_offer(
                choices,
                &current,
                None,
                "macos",
                "aarch64",
                |_| unreachable!()
            )
            .unwrap()
            .unwrap()
            .version,
            "0.5.0"
        );
        let stable = version("0.5.0").unwrap();
        let choices = vec![
            mac_release("v0.7.0-beta.2"),
            mac_release("v0.6.0"),
            mac_release("v0.5.1"),
        ];
        assert_eq!(
            select_offer(
                choices,
                &stable,
                None,
                "macos",
                "aarch64",
                |_| unreachable!()
            )
            .unwrap()
            .unwrap()
            .version,
            "0.6.0"
        );
    }
    #[test]
    fn drafts_misclassified_versions_and_downgrades_are_excluded() {
        let current = version("0.5.0-beta.2").unwrap();
        let mut draft = mac_release("v0.6.0-beta.1");
        draft.draft = true;
        let mut mislabeled = mac_release("v0.6.0-beta.2");
        mislabeled.prerelease = false;
        let mut mislabeled_stable = mac_release("v0.6.0");
        mislabeled_stable.prerelease = true;
        assert!(select_offer(
            vec![
                draft,
                mislabeled,
                mislabeled_stable,
                mac_release("v0.5.0-beta.1"),
                mac_release("v0.5.0-beta.2")
            ],
            &current,
            None,
            "macos",
            "aarch64",
            |_| unreachable!()
        )
        .unwrap()
        .is_none());
    }
    #[test]
    fn confirmation_never_substitutes_a_newer_release() {
        let current = version("0.5.0-beta.1").unwrap();
        let accepted = version("0.5.0-beta.2").unwrap();
        let choices = vec![mac_release("v0.5.0-beta.3"), mac_release("v0.5.0-beta.2")];
        assert_eq!(
            select_offer(
                choices,
                &current,
                Some(&accepted),
                "macos",
                "aarch64",
                |_| unreachable!()
            )
            .unwrap()
            .unwrap()
            .version,
            "0.5.0-beta.2"
        );
        assert!(select_offer(
            vec![mac_release("v0.5.0-beta.3")],
            &current,
            Some(&accepted),
            "macos",
            "aarch64",
            |_| unreachable!()
        )
        .unwrap()
        .is_none());
        let mut withdrawn = mac_release("v0.5.0-beta.2");
        withdrawn.draft = true;
        assert!(select_offer(
            vec![withdrawn, mac_release("v0.5.0-beta.3")],
            &current,
            Some(&accepted),
            "macos",
            "aarch64",
            |_| unreachable!()
        )
        .unwrap()
        .is_none());
        assert!(select_offer(
            vec![mac_release("0.5.0-beta.2"), mac_release("v0.5.0-beta.2")],
            &current,
            Some(&accepted),
            "macos",
            "aarch64",
            |_| unreachable!()
        )
        .is_err());
        let stable = version("0.5.0").unwrap();
        let beta = version("0.6.0-beta.2").unwrap();
        assert!(select_offer(
            vec![mac_release("v0.6.0-beta.2")],
            &stable,
            Some(&beta),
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
    #[test]
    fn policy_urls_cover_supported_platforms() {
        assert_eq!(
            policy_url("macos", "aarch64").as_deref(),
            Some("https://services.mihaliks.ru/api/v1/policy/miloadly/macos-arm64")
        );
        assert_eq!(
            policy_url("macos", "x86_64").as_deref(),
            Some("https://services.mihaliks.ru/api/v1/policy/miloadly/macos-x64")
        );
        assert_eq!(
            policy_url("windows", "x86_64").as_deref(),
            Some("https://services.mihaliks.ru/api/v1/policy/miloadly/windows-x64")
        );
        assert_eq!(
            policy_url("linux", "x86_64").as_deref(),
            Some("https://services.mihaliks.ru/api/v1/policy/miloadly/linux-x64")
        );
        assert!(policy_url("linux", "aarch64").is_none());
        assert!(policy_url("windows", "aarch64").is_none());
    }
    #[test]
    fn policy_parsing_accepts_empty_minimum_and_rejects_invalid_versions() {
        let empty = parse_policy(br#"{"version":"0.5.0-beta.5","minimum":""}"#).unwrap();
        assert_eq!(empty.version, "0.5.0-beta.5");
        assert!(empty.minimum.is_empty());
        assert!(parse_policy(br#"{"version":"0.5.0-beta.5"}"#).is_some());
        assert!(parse_policy(br#"{"version":"0.5.0-beta.5","minimum":"0.5.0"}"#).is_some());
        assert!(parse_policy(b"not json").is_none());
        assert!(parse_policy(br#"{"version":"bad","minimum":""}"#).is_none());
        assert!(parse_policy(br#"{"version":"0.5.0-beta.5","minimum":"bad"}"#).is_none());
        assert!(parse_policy(br#"{"version":"0.5.0+build","minimum":""}"#).is_none());
        assert!(parse_policy(br#"{"version":"0.5.0-beta.5","minimum":"0.5.0+1"}"#).is_none());
        assert!(parse_policy(br#"{"version":"0.5.0-beta.5","minimum":""}"#).is_some());
    }
    fn beta5_offer(current: &Version) -> Offer {
        offer_from_release(
            mac_release("v0.5.0-beta.5"),
            current,
            "macos",
            "aarch64",
            |_| unreachable!(),
        )
        .unwrap()
        .unwrap()
    }
    #[test]
    fn mandatory_requires_current_below_minimum_within_matching_offer() {
        let current = version("0.5.0-beta.4").unwrap();
        let offer = beta5_offer(&current);
        let policy = |version: &str, minimum: &str| UpdatePolicy {
            version: version.into(),
            minimum: minimum.into(),
        };
        assert!(is_mandatory(
            &current,
            &offer,
            &policy("0.5.0-beta.5", "0.5.0-beta.5")
        ));
        assert!(!is_mandatory(
            &current,
            &offer,
            &policy("0.5.0-beta.5", "0.5.0-beta.3")
        ));
        assert!(!is_mandatory(
            &current,
            &offer,
            &policy("0.5.0-beta.5", "0.5.0-beta.4")
        ));
        assert!(!is_mandatory(
            &current,
            &offer,
            &policy("0.5.0-beta.5", "")
        ));
        assert!(is_mandatory(
            &current,
            &offer,
            &policy("0.5.0-beta.5", " 0.5.0-beta.5 ")
        ));
        assert!(!is_mandatory(
            &current,
            &offer,
            &policy("0.5.0-beta.4", "0.5.0-beta.4")
        ));
        assert!(!is_mandatory(
            &current,
            &offer,
            &policy("0.5.0-beta.5", "0.5.0-beta.6")
        ));
        assert!(!is_mandatory(
            &current,
            &offer,
            &policy("0.5.0-beta.5", "0.5.0")
        ));
        assert!(!is_mandatory(
            &current,
            &offer,
            &policy("0.5.0-beta.6", "0.5.0-beta.5")
        ));
        let equal = version("0.5.0-beta.5").unwrap();
        assert!(!is_mandatory(
            &equal,
            &offer,
            &policy("0.5.0-beta.5", "0.5.0-beta.5")
        ));
        let older = version("0.5.0-beta.3").unwrap();
        assert!(is_mandatory(
            &older,
            &offer,
            &policy("0.5.0-beta.5", "0.5.0-beta.4")
        ));
        assert!(is_mandatory(
            &older,
            &offer,
            &policy("0.5.0-beta.5", "0.5.0-beta.5")
        ));
    }
    #[test]
    fn offline_or_mismatched_policy_keeps_optional_offer() {
        let current = version("0.5.0-beta.4").unwrap();
        let offer = beta5_offer(&current);
        let offline = apply_policy(Some(offer), &current, None).unwrap();
        assert!(!offline.mandatory);
        assert_eq!(serde_json::to_value(&offline).unwrap()["mandatory"], false);
        let matching = UpdatePolicy {
            version: "0.5.0-beta.5".into(),
            minimum: "0.5.0-beta.5".into(),
        };
        let required = apply_policy(Some(offline), &current, Some(matching)).unwrap();
        assert!(required.mandatory);
        assert_eq!(serde_json::to_value(&required).unwrap()["mandatory"], true);
        let mismatched = UpdatePolicy {
            version: "0.5.0-beta.6".into(),
            minimum: "0.5.0-beta.5".into(),
        };
        let optional = apply_policy(Some(required), &current, Some(mismatched)).unwrap();
        assert!(!optional.mandatory);
        assert_eq!(optional.version, "0.5.0-beta.5");
    }
}
