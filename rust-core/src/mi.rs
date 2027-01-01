//! Optional Mi ID. The watched directory never owns downloaded releases.
//! Network staging is outside run.lock. Only the same session may commit a batch.
use super::*;
use reqwest::blocking::{Client, Response};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{ED25519, UnparsedPublicKey},
};

const SITE: &str = "https://solutions.mihaliks.ru";
const MAX_IPA: u64 = 256 * 1024 * 1024;
const PRODUCTS: [(&str, &str, &str); 3] = [
    (
        "misound",
        "ru.mihaliks.miwave",
        "P+I435sSRuBl5klJz4mo+5jI7gOqVJS/ic+KSfkJH8c=",
    ),
    (
        "miday",
        "ru.mihaliks.miday.next.ios",
        "LuXppQbbT5owjXEscW26q2A7TpNkQxgLH/gfhIdiWjg=",
    ),
    (
        "mivoice",
        "ru.mihaliks.mivoice.ios",
        "UJ/54Pp50uTrNpQebzs2d2yqyMQZHf5HTxAv0IwslJA=",
    ),
];

fn random_id<const N: usize>() -> Result<String> {
    let mut buf = [0; N];
    SystemRandom::new()
        .fill(&mut buf)
        .map_err(|_| anyhow!("Random source unavailable"))?;
    Ok(buf.iter().map(|b| format!("{b:02X}")).collect())
}
fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(12))
        .build()?)
}
fn entry(s: &V) -> Result<keyring::Entry> {
    Ok(keyring::Entry::new(
        "ru.mihaliks.miloadly.mi-id",
        s["mi_session"].as_str().context("Mi ID")?,
    )?)
}
fn body(response: Response) -> Result<V> {
    if !response.status().is_success() {
        bail!("Mi ID unavailable")
    }
    let mut bytes = Vec::new();
    response.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 2 * 1024 * 1024 {
        bail!("Mi ID reply too large")
    }
    Ok(serde_json::from_slice(&bytes)?)
}
fn revoke(token: &str) {
    if let Ok(http) = client() {
        let _ = http
            .delete(format!("{SITE}/api/v1/session"))
            .bearer_auth(token)
            .timeout(Duration::from_secs(5))
            .send();
    }
}
pub(super) fn login(c: &Config, s: &mut V) -> Result<()> {
    if s["mi_session"].is_string() {
        bail!("Сначала выйдите из Mi ID")
    }
    let credentials: V = serde_json::from_reader(std::io::stdin().take(4097))
        .map_err(|_| anyhow!("Проверьте логин и пароль"))?;
    let reply = client()?
        .post(format!("{SITE}/api/v1/session"))
        .header("X-Mi-Client", "mac")
        .json(&json!({"login":credentials["login"],"password":credentials["password"]}))
        .send()
        .map_err(|_| anyhow!("Mi ID недоступен"))?;
    if reply.status() == 401 {
        bail!("Проверьте логин и пароль")
    }
    let reply = body(reply)?;
    let token = txt(&reply["token"]);
    if !token.starts_with("mi_") || txt(&reply["login"]).is_empty() {
        bail!("Mi ID недоступен")
    }
    s["mi_session"] = json!(random_id::<16>()?);
    s["mi_id"] = json!({"login":reply["login"],"targets":{},"error":""});
    let save = (|| -> Result<()> {
        let vault = entry(s)?;
        vault
            .set_password(token)
            .map_err(|_| anyhow!("Откройте хранилище паролей"))?;
        if let Err(e) = c.save(s) {
            let _ = vault.delete_credential();
            return Err(e);
        }
        Ok(())
    })();
    if save.is_err() {
        revoke(token)
    }
    save
}
pub(super) fn logout(c: &Config, s: &mut V) -> Result<()> {
    if !s["mi_session"].is_string() {
        return Ok(());
    }
    let vault = entry(s)?;
    let token = vault.get_password().ok();
    clear(s);
    c.save(s)?;
    if let Some(token) = token {
        revoke(&token)
    }
    prune(c, s)?;
    match vault.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => bail!("Проверьте сессию в профиле Mi ID"),
    }
}
fn clear(s: &mut V) {
    replace_files(s, json!({}));
    for k in ["mi_id", "mi_session", "mi_checked", "mi_waiting"] {
        remove(s, k)
    }
}
fn replace_files(s: &mut V, files: V) {
    for (app, old) in entries(&s["mi_files"]) {
        let bid = txt(&old["bundle_id"]);
        if files[&app]["sha256"] != old["sha256"] {
            for field in ["pending", "approvals"] {
                if s[field][bid]["sha256"] == old["sha256"] {
                    remove(&mut s[field], bid)
                }
            }
        }
    }
    s["mi_files"] = files;
}
fn cache(c: &Config) -> Result<PathBuf> {
    let dir = c.state.join("mi-ipa");
    if !dir.try_exists()? {
        fs::create_dir(&dir)?
    }
    if !dir.symlink_metadata()?.file_type().is_dir() {
        bail!("Unsafe Mi ID directory")
    }
    Ok(dir)
}
fn valid_sha(sha: &str) -> bool {
    sha.len() == 64
        && sha
            .bytes()
            .all(|x| x.is_ascii_hexdigit() && !x.is_ascii_uppercase())
}
fn path_for(c: &Config, sha: &str) -> Result<PathBuf> {
    if !valid_sha(sha) {
        bail!("Bad SHA")
    }
    Ok(cache(c)?.join(format!("{sha}.ipa")))
}
// No wildcard deletes. Retain even offline iPhones' exact renewal originals.
pub(super) fn prune(c: &Config, s: &mut V) -> Result<()> {
    let owned = entries(&s["mi_owned"]);
    if owned.is_empty() {
        return Ok(());
    }
    let mut keep = BTreeSet::new();
    for file in entries(&s["mi_files"]).values() {
        keep.insert(txt(&file["sha256"]).to_owned());
    }
    for dev in entries(&s["devices"]).values() {
        for app in entries(&dev["apps"]).values() {
            keep.insert(txt(&app["ipa_sha256"]).to_owned());
        }
    }
    let mut changed = false;
    for (sha, _) in owned {
        if keep.contains(&sha) {
            continue;
        }
        let p = path_for(c, &sha)?;
        if p.try_exists()? {
            if !p.symlink_metadata()?.is_file() || digest(&p)? != sha {
                continue;
            }
            fs::remove_file(p)?;
        }
        remove(&mut s["mi_owned"], &sha);
        changed = true;
    }
    if changed {
        c.save(s)?
    }
    Ok(())
}
pub(super) fn merge(s: &V, best: &mut Dict) {
    if !s["mi_session"].is_string() {
        return;
    }
    for i in entries(&s["mi_files"]).into_values() {
        let bid = txt(&i["bundle_id"]).to_owned();
        if !Path::new(txt(&i["path"])).is_file() {
            continue;
        }
        if let Some(local) = best.get(&bid) {
            let key = |v: &V| {
                (
                    version_key(txt(&v["version"])),
                    version_key(txt(&v["build"])),
                )
            };
            if key(local) > key(&i) {
                continue;
            }
        }
        best.insert(bid, i);
    }
}
pub(super) fn retained(c: &Config, i: &V) -> Result<PathBuf> {
    let p = path_for(c, txt(&i["sha256"]))?;
    if !p.symlink_metadata()?.is_file() || p != Path::new(txt(&i["path"])) {
        bail!("Invalid Mi ID archive")
    }
    Ok(p)
}
fn verified(path: &Path, a: &V, bid: &str, key: &str) -> Result<V> {
    let bytes = fs::read(path)?;
    if a["bytes"] != bytes.len() || format!("{:x}", Sha256::digest(&bytes)) != txt(&a["sha256"]) {
        bail!("IPA checksum")
    }
    UnparsedPublicKey::new(&ED25519, STANDARD.decode(key)?)
        .verify(&bytes, &STANDARD.decode(txt(&a["detached"]))?)
        .map_err(|_| anyhow!("IPA signature"))?;
    let mut i = ipa_info(path)?;
    if i["bundle_id"] != bid || i["version"] != a["version"] || i["build"] != a["build"].to_string()
    {
        bail!("IPA metadata")
    }
    i["sha256"] = a["sha256"].clone();
    i["mi_app"] = a["app"].clone();
    Ok(i)
}

struct Staged {
    info: V,
    file: Option<NamedTempFile>,
}
fn stage(
    c: &Config,
    http: &Client,
    token: &str,
    a: &V,
    bid: &str,
    key: &str,
    old: &V,
) -> Result<Staged> {
    let name = txt(&a["name"]);
    let size = a["bytes"].as_u64().context("IPA size")?;
    if !(1..=MAX_IPA).contains(&size)
        || !name.ends_with(".ipa")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        bail!("Invalid IPA")
    }
    let dest = path_for(c, txt(&a["sha256"]))?;
    if dest.try_exists()? {
        let meta = dest.symlink_metadata()?;
        if !meta.is_file() || meta.len() != size {
            bail!("Invalid cache entry")
        }
        if old["sha256"] == a["sha256"]
            && old["bundle_id"] == bid
            && old["version"] == a["version"]
            && old["build"] == a["build"].to_string()
            && old["stamp"] == signature(&meta)
        {
            return Ok(Staged {
                info: old.clone(),
                file: None,
            });
        }
        return Ok(Staged {
            info: verified(&dest, a, bid, key)?,
            file: None,
        });
    }
    let r = http
        .get(format!("{SITE}/download/{name}"))
        .bearer_auth(token)
        .timeout(Duration::from_secs(120))
        .send()?;
    if r.status() != 200 {
        bail!("IPA unavailable")
    }
    let mut file = NamedTempFile::new_in(cache(c)?)?;
    if std::io::copy(&mut r.take(size + 1), &mut file)? != size {
        bail!("Truncated IPA")
    }
    file.as_file().sync_all()?;
    let info = verified(file.path(), a, bid, key)?;
    Ok(Staged {
        info,
        file: Some(file),
    })
}

#[derive(Default)]
pub(super) struct Inbox {
    session: String,
    requests: Vec<V>,
    done: Vec<String>,
}
impl Inbox {
    pub(super) fn take(&self, s: &V, id: &str, i: &V) -> Option<String> {
        if self.session.is_empty()
            || self.session != txt(&s["mi_session"])
            || !i["mi_app"].is_string()
        {
            return None;
        }
        let target = &s["mi_id"]["targets"][id];
        let r = self.requests.iter().find(|r| {
            target.is_string()
                && r["target"] == *target
                && r["app"] == i["mi_app"]
                && r["sha256"] == i["sha256"]
                && r["version"] == i["version"]
        })?;
        r["id"].as_str().map(str::to_owned)
    }
    pub(super) fn completed(&mut self, request: Option<String>) {
        if let Some(id) = request {
            self.done.push(id)
        }
    }
    pub(super) fn acknowledge(self, c: &Config) -> Result<()> {
        if self.done.is_empty() {
            return Ok(());
        }
        let s = c.load()?;
        if self.session != txt(&s["mi_session"]) {
            return Ok(());
        }
        let token = entry(&s)?.get_password()?;
        let http = client()?;
        for id in self.done {
            http.post(format!("{SITE}/api/v1/miloadly/ack"))
                .bearer_auth(&token)
                .json(&json!({"id":id}))
                .send()?
                .error_for_status()?;
        }
        Ok(())
    }
}
#[derive(Default)]
struct Batch {
    staged: Vec<Staged>,
    targets: V,
    requests: Vec<V>,
    error: &'static str,
    expired: bool,
}
fn fetch(c: &Config, s: &V) -> Result<Batch> {
    let http = client()?;
    let token = entry(s)?.get_password()?;
    let catalog = http
        .get(format!("{SITE}/api/v1/catalog"))
        .bearer_auth(&token)
        .send()?;
    if catalog.status() == 401 {
        return Ok(Batch {
            expired: true,
            ..Default::default()
        });
    }
    let catalog = body(catalog)?;
    let mut batch = Batch::default();
    for (app, bid, key) in PRODUCTS {
        let Some(a) = catalog
            .as_array()
            .context("Catalog")?
            .iter()
            .find(|a| a["app"] == app && a["platform"] == "ios")
        else {
            continue;
        };
        match stage(c, &http, &token, a, bid, key, &s["mi_files"][app]) {
            Ok(item) => batch.staged.push(item),
            Err(_) => batch.error = "Не удалось загрузить или проверить IPA",
        }
    }
    let mut targets = json!({});
    let mut codes = Vec::new();
    for id in entries(&s["devices"]).keys().take(64) {
        let code = match s["mi_id"]["targets"][id].as_str() {
            Some(v) => v.to_string(),
            None => random_id::<5>()?,
        };
        targets[id] = json!(code);
        codes.push(code);
    }
    let poll = http
        .post(format!("{SITE}/api/v1/miloadly/poll"))
        .bearer_auth(&token)
        .json(&json!({"targets":codes}))
        .send();
    match poll {
        Ok(r) if r.status() == 401 => batch.expired = true,
        Ok(r) if r.status() == 200 => {
            let reply = body(r)?;
            batch.targets = targets;
            batch.requests = arr(&reply["requests"]).clone();
        }
        _ => batch.error = "Запросы iPhone недоступны",
    }
    Ok(batch)
}
fn commit(c: &Config, s: &mut V, batch: Batch) -> Result<Inbox> {
    if batch.expired {
        if let Ok(vault) = entry(s) {
            let _ = vault.delete_credential();
        }
        clear(s);
        c.save(s)?;
        prune(c, s)?;
        return Ok(Inbox::default());
    }
    let mut files = json!({});
    for item in batch.staged {
        let mut i = item.info;
        let sha = txt(&i["sha256"]).to_owned();
        let dest = path_for(c, &sha)?;
        if let Some(file) = item.file {
            file.persist_noclobber(&dest).map_err(|e| e.error)?;
            s["mi_owned"][&sha] = json!(true);
        }
        i["path"] = json!(dest);
        i["stamp"] = signature(&dest.symlink_metadata()?);
        let app = txt(&i["mi_app"]).to_owned();
        files[&app] = i;
    }
    replace_files(s, files);
    s["mi_checked"] = json!(now());
    s["mi_id"]["error"] = json!(batch.error);
    if batch.targets.is_object() {
        s["mi_waiting"] = json!(!batch.requests.is_empty());
        s["mi_id"]["targets"] = batch.targets;
    }
    c.save(s)?;
    if batch.error.is_empty() {
        prune(c, s)?
    }
    Ok(Inbox {
        session: txt(&s["mi_session"]).into(),
        requests: batch.requests,
        done: vec![],
    })
}
// The normal agent wakes every 8 s. Only signed-in clients contact Mi ID.
pub(super) fn refresh(c: &Config, force: bool) -> Result<Inbox> {
    let before = c.load()?;
    if !before["mi_session"].is_string() || c.state.join("update-requested").is_file() {
        return Ok(Inbox::default());
    }
    let age = now() - num(&before["mi_checked"]);
    // The server retains exact, unacknowledged tickets for 24 hours. Ask again
    // on the next pass while one is pending, including after a desktop restart.
    // Never replay an approval locally after expiry, revocation or a new release.
    if !force && before["mi_waiting"] != true && (0.0..12.).contains(&age) {
        return Ok(Inbox::default());
    }
    let result = fetch(c, &before);
    let _guard = c.lock()?;
    let mut s = c.load()?;
    if before["mi_session"] != s["mi_session"]
        || before["mi_checked"] != s["mi_checked"]
        || c.state.join("update-requested").is_file()
    {
        return Ok(Inbox::default());
    }
    match result {
        Ok(batch) => commit(c, &mut s, batch),
        Err(_) => {
            s["mi_id"]["error"] = json!("Проверьте сеть и вход в Mi ID");
            s["mi_checked"] = json!(now());
            c.save(&s)?;
            Ok(Inbox::default())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    fn release(c: &Config, version: &str) -> (NamedTempFile, V, String) {
        let mut f = NamedTempFile::new_in(cache(c).unwrap()).unwrap();
        let mut z = zip::ZipWriter::new(f.as_file_mut());
        z.start_file(
            "Payload/Test.app/Info.plist",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        write!(z,r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>ru.mihaliks.miwave</string><key>CFBundleShortVersionString</key><string>{version}</string><key>CFBundleVersion</key><string>12</string></dict></plist>"#).unwrap();
        z.finish().unwrap();
        let data = fs::read(f.path()).unwrap();
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let a = json!({"app":"misound","version":version,"build":12,"bytes":data.len(),"sha256":digest(f.path()).unwrap(),"detached":STANDARD.encode(key.sign(&data).as_ref())});
        (f, a, STANDARD.encode(key.public_key().as_ref()))
    }
    fn batch(c: &Config, version: &str) -> Batch {
        let (file, a, key) = release(c, version);
        let info = verified(file.path(), &a, PRODUCTS[0].1, &key).unwrap();
        Batch {
            targets: json!({"A":"ABCDEF1234","B":"DEFABC1234"}),
            staged: vec![Staged {
                file: Some(file),
                info,
            }],
            requests: vec![
                json!({"app":"misound","target":"ABCDEF1234","id":"ticket","version":version,"sha256":a["sha256"]}),
            ],
            ..Default::default()
        }
    }
    fn session(c: &Config) -> V {
        let mut s = c.load().unwrap();
        s["mi_session"] = json!("fake");
        s["mi_id"] = json!({"login":"test"});
        s
    }
    #[test]
    fn checks_entire_signed_archive_and_product() {
        let (_home, c) = crate::tests::config();
        let (f, mut a, key) = release(&c, "1.2.3");
        let bid = PRODUCTS[0].1;
        assert!(verified(f.path(), &a, bid, &key).is_ok());
        assert!(verified(f.path(), &a, PRODUCTS[1].1, &key).is_err());
        assert!(verified(f.path(), &a, bid, PRODUCTS[0].2).is_err());
        for (field, val) in [
            ("version", json!("1.2.4")),
            ("sha256", json!("0".repeat(64))),
            ("build", json!(20)),
            ("bytes", json!(3)),
        ] {
            let mut bad = a.clone();
            bad[field] = val;
            assert!(verified(f.path(), &bad, bid, &key).is_err());
        }
        fs::write(f.path(), b"invalid").unwrap();
        a["bytes"] = json!(7);
        a["sha256"] = json!(digest(f.path()).unwrap());
        assert!(verified(f.path(), &a, bid, &key).is_err());
    }
    #[test]
    fn prune_only_owned_and_unused_originals() {
        let (_home, c) = crate::tests::config();
        let mut s = session(&c);
        let manual = c.apps.join("old.ipa");
        fs::write(&manual, "mine").unwrap();
        let other = cache(&c).unwrap().join("untracked.ipa");
        fs::write(&other, "mine").unwrap();
        commit(&c, &mut s, batch(&c, "1.1.1")).unwrap();
        let first = s["mi_files"]["misound"].clone();
        let file = retained(&c, &first).unwrap();
        s["devices"]["offline"]["apps"]["app"]["ipa_sha256"] = first["sha256"].clone();
        commit(&c, &mut s, batch(&c, "1.1.2")).unwrap();
        assert!(file.exists());
        let next = retained(&c, &s["mi_files"]["misound"]).unwrap();
        s["devices"] = json!({});
        prune(&c, &mut s).unwrap();
        assert!(!file.exists() && next.exists());
        fs::write(&next, b"modified").unwrap();
        clear(&mut s);
        prune(&c, &mut s).unwrap();
        assert!(next.exists() && manual.exists() && other.exists());
        assert!(s["mi_files"] == json!({}));
    }
    #[test]
    fn unavailable_poll_preserves_pairing_and_wait_without_replaying_ticket() {
        let (_home, c) = crate::tests::config();
        let mut s = session(&c);
        commit(&c, &mut s, batch(&c, "1.2.3")).unwrap();
        let targets = s["mi_id"]["targets"].clone();
        let failed = Batch {
            error: "Запросы iPhone недоступны",
            ..Default::default()
        };
        assert!(commit(&c, &mut s, failed).unwrap().requests.is_empty());
        let mut s = c.load().unwrap();
        assert_eq!(s["mi_id"]["targets"], targets);
        assert_eq!(s["mi_waiting"], true);
        let empty = Batch {
            targets,
            ..Default::default()
        };
        commit(&c, &mut s, empty).unwrap();
        assert_eq!(s["mi_waiting"], false);
    }

    #[test]
    fn only_exact_request_matches() {
        let (_home, c) = crate::tests::config();
        let mut s = session(&c);
        let inbox = commit(&c, &mut s, batch(&c, "1.2.3")).unwrap();
        let i = &s["mi_files"]["misound"];
        assert_eq!(inbox.take(&s, "A", i).as_deref(), Some("ticket"));
        assert_eq!(inbox.take(&s, "B", i), None);
        for k in ["version", "mi_app", "sha256"] {
            let mut bad = i.clone();
            bad[k] = json!("other");
            assert!(inbox.take(&s, "A", &bad).is_none());
        }
        let mut other = s.clone();
        other["mi_session"] = json!("new");
        assert!(inbox.take(&other, "A", i).is_none());
    }
    #[test]
    fn backoff_redacts_engine_output_and_limits_signing_retries() {
        assert_eq!(
            [1, 2, 3, 4, 5, 25].map(retry_delay),
            [8, 20, 45, 90, 300, 300]
        );
        assert_eq!(
            signing_failure("Device private-udid not found"),
            ("Нет связи с iPhone", true)
        );
        assert_eq!(
            signing_failure("DeviceLocked"),
            ("Разблокируйте iPhone", true)
        );
        assert!(!signing_failure("Apple has locked this Apple ID").1);
        assert!(!signing_failure("maximum number of apps").1);
        assert!(!signing_failure("PairingRefused").1);
        assert!(!signing_failure("AnisetteNotProvisioned").1);
        assert!(signing_failure("Device stayed asleep on Wi-Fi").1);
    }

    #[cfg(unix)]
    #[test]
    fn phone_request_recovers_after_wifi_loss_and_confirms_before_ack() {
        let (_home, c) = crate::tests::config();
        let mut s = session(&c);
        let mut inbox = commit(&c, &mut s, batch(&c, "1.2.3")).unwrap();
        let bid = PRODUCTS[0].1;
        s["auto_update"] = json!(false);
        s["auto_renew"] = json!(false);
        assert_eq!(s["mi_waiting"], true);
        write_json(
            &c.sidelight.join("accounts.json"),
            &json!({"selected_account":"demo","accounts":{"demo":{}}}),
        )
        .unwrap();
        fs::write(&c.probe,r#"#!/bin/sh
dir=$(dirname "$0")
case "$1" in
devices) if [ -e "$dir/offline" ]; then echo '[]'; else echo '[{"udid":"A","transport":"wifi"}]'; fi ;;
installed) v='"11 1.2.2"'
if [ -e "$dir/receipt" ]; then v='"12 1.2.3"'; fi
if [ -e "$dir/missing" ]; then v=null; fi
echo '{"errors":[],"apps":{"ru.mihaliks.miwave":'"$v"'}}' ;;
contents) echo '{"apps":[]}' ;;
esac
"#).unwrap();
        fs::write(
            &c.engine,
            r#"#!/bin/sh
dir=$(dirname "$0")
[ "$1" = sign ] && [ "$8" = A ] || exit 1
echo attempt >> "$dir/count"
if [ ! -e "$dir/attempted" ]; then
 touch "$dir/attempted"
 echo 'Device private-udid not found' >&2
 exit 1
fi
exit 0
"#,
        )
        .unwrap();
        private(&c.probe, 0o700);
        private(&c.engine, 0o700);
        let pass =
            |s: &mut V, inbox: &mut Inbox| sync_impl(&c, s, None, false, false, inbox).unwrap();
        let mark = |name: &str| fs::write(c.home.join(name), b"").unwrap();
        let count = || {
            fs::read_to_string(c.home.join("count"))
                .unwrap_or_default()
                .lines()
                .count()
        };
        mark("offline");
        pass(&mut s, &mut inbox);
        fs::remove_file(c.home.join("offline")).unwrap();
        mark("missing");
        pass(&mut s, &mut inbox);
        assert_eq!(count(), 0);
        assert!(inbox.done.is_empty());
        // A local approval allows an install, but it does not prove its success.
        let mut first = s.clone();
        let mut first_inbox = Inbox {
            session: inbox.session.clone(),
            requests: inbox.requests.clone(),
            ..Default::default()
        };
        let item = first["mi_files"]["misound"].clone();
        approve(&mut first, bid, &item, &Some("A".into()), now());
        mark("attempted");
        pass(&mut first, &mut first_inbox);
        pass(&mut first, &mut first_inbox);
        assert_eq!(count(), 1);
        assert!(first_inbox.done.is_empty());
        assert_eq!(
            first["devices"]["A"]["apps"][bid]["last_error"],
            "Ждём подтверждения от iPhone"
        );
        fs::remove_file(c.home.join("attempted")).unwrap();
        fs::remove_file(c.home.join("count")).unwrap();
        c.save(&s).unwrap();
        fs::remove_file(c.home.join("missing")).unwrap();
        // An older automatic attempt cannot postpone a new iPhone request.
        s["devices"]["A"]["apps"][bid] = json!({"last_result":"error","retry_after":now()+290.});
        pass(&mut s, &mut inbox);
        assert_eq!(count(), 1);
        let r = &s["devices"]["A"]["apps"][bid];
        assert_eq!(r["last_error"], "Нет связи с iPhone");
        assert_eq!(num(&r["retry_after"]) - num(&r["last_attempt"]), 8.);
        assert!(!fs::read_to_string(&c.log).unwrap().contains("private-udid"));
        assert!(inbox.done.is_empty());
        s = c.load().unwrap();
        pass(&mut s, &mut inbox);
        assert_eq!(count(), 1);
        s["devices"]["A"]["apps"][bid]["retry_after"] = json!(0);
        pass(&mut s, &mut inbox);
        assert_eq!(count(), 2);
        assert!(
            inbox.done.is_empty(),
            "exit 0 without an installed version is not a receipt"
        );
        mark("receipt");
        pass(&mut s, &mut inbox);
        assert_eq!(count(), 2);
        assert_eq!(inbox.done, vec!["ticket"]);
        assert_eq!(s["devices"]["A"]["apps"][bid]["version"], "1.2.3");
        assert!(s["pending"][bid].is_null());
        assert_eq!(s["auto_update"], false);
    }

    #[cfg(unix)]
    #[test]
    fn paired_request_auto_update_and_no_first_install() {
        let (_home, c) = crate::tests::config();
        let mut s = session(&c);
        let mut inbox = commit(&c, &mut s, batch(&c, "1.2.3")).unwrap();
        let bid = PRODUCTS[0].1;
        write_json(
            &c.sidelight.join("accounts.json"),
            &json!({"selected_account":"demo","accounts":{"demo":{}}}),
        )
        .unwrap();
        fs::write(&c.probe,r#"#!/bin/sh
case "$1" in
devices) echo '[{"udid":"A","transport":"Network"},{"udid":"B","transport":"USB"},{"udid":"C","transport":"USB"}]' ;;
installed) v='"11 1.2.2"'; if [ "$3" = C ]; then v=null; fi
if [ -f "$(dirname "$0")/$3.receipt" ]; then v='"12 1.2.3"'; fi
echo '{"errors":[],"apps":{"ru.mihaliks.miwave":'"${v}"'}}' ;;
contents) echo '{"apps":[]}' ;;
esac
"#).unwrap();
        fs::write(
            &c.engine,
            r#"#!/bin/sh
[ "$1" = sign ] && [ "$7" = --udid ] || exit 1
echo "$8" >> "$(dirname "$0")/$8.receipt"
"#,
        )
        .unwrap();
        private(&c.probe, 0o700);
        private(&c.engine, 0o700);
        let i = s["mi_files"]["misound"].clone();
        pending(&mut s, bid, &i, "test", now());
        s["dismissed"][bid] = json!(decision(&i));
        s["auto_renew"] = json!(false);
        c.save(&s).unwrap();
        let pass =
            |s: &mut V, inbox: &mut Inbox| sync_impl(&c, s, None, false, false, inbox).unwrap();
        assert!(arr(&pass(&mut s, &mut Inbox::default())["installed"]).is_empty());
        // Keep notification UX outside headless tests.
        s["devices"]["B"]["apps"][bid]["retry_after"] = json!(now() + 90.);
        s["devices"]["B"]["apps"][bid]["last_result"] = json!("error");
        assert_eq!(arr(&pass(&mut s, &mut inbox)["installed"]).len(), 1);
        assert_eq!(inbox.done, vec!["ticket"]);
        assert!(c.home.join("A.receipt").exists() && !c.home.join("B.receipt").exists());
        s["auto_update"] = json!(true);
        s["devices"]["B"]["apps"][bid]["retry_after"] = json!(0);
        assert_eq!(
            arr(&pass(&mut s, &mut Inbox::default())["installed"]).len(),
            1
        );
        assert!(c.home.join("B.receipt").exists() && !c.home.join("C.receipt").exists());
        assert!(arr(&pass(&mut s, &mut inbox)["installed"]).is_empty());
        assert_eq!(fs::read_to_string(c.home.join("A.receipt")).unwrap(), "A\n");
    }
}
