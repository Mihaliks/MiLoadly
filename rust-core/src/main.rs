use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{LocalResult, TimeZone};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;
mod mi;
const DAY: f64 = 86400.;
const AGENT_LABEL: &str = "ru.mihaliks.miloadly.agent";
type Dict = BTreeMap<String, V>;
struct Config {
    home: PathBuf,
    apps: PathBuf,
    state: PathBuf,
    library: PathBuf,
    icons: PathBuf,
    tmp: PathBuf,
    log: PathBuf,
    sidelight: PathBuf,
    engine: PathBuf,
    probe: PathBuf,
    exe: PathBuf,
    user: PathBuf,
}
/// Settings live with the existing atomic state transaction so every agent pass sees the latest values.
/// The original Apps folder remains the default; custom paths never relocate user state or originals.
fn settings_json(c: &Config, s: &V) -> V {
    let v = &s["settings"];
    let lang = match txt(&v["language"]) {
        "ru" => "ru",
        "en" => "en",
        "de" => "de",
        "es" => "es",
        "fr" => "fr",
        _ => "system",
    };
    let mode = match txt(&v["renew_mode"]) {
        "daily" => "daily",
        "before_3_days" => "before_3_days",
        "before_1_day" => "before_1_day",
        _ => "adaptive",
    };
    let hour = v["renew_hour"].as_u64().filter(|n| *n <= 23);
    json!({"language":lang,"renew_mode":mode,"renew_hour":hour,
           "apps_dir":configured_apps_dir(c,s),"default_apps_dir":c.apps})
}
fn configured_apps_dir(c: &Config, s: &V) -> PathBuf {
    let path = Path::new(txt(&s["settings"]["apps_dir"]));
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        c.apps.clone()
    }
}
fn validate_apps_dir(c: &Config, path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() {
        bail!("Apps folder must be an absolute path")
    }
    let real = fs::canonicalize(path).context("Apps folder must exist and be accessible")?;
    if !real.is_dir() || real.parent().is_none() {
        bail!("Choose an ordinary directory, not a filesystem root")
    }
    for protected in [&c.state, &c.library] {
        let protected = fs::canonicalize(protected)?;
        if real.starts_with(&protected) || protected.starts_with(&real) {
            bail!("Apps folder must not contain or be inside MiLoadly's State or Library")
        }
    }
    Ok(real)
}
/// The next local wall-clock hour strictly after the last signing. A DST gap moves to the
/// next valid local instant; repeated hours choose the first instant after signing.
fn next_local_hour(anchor: f64, hour: u32) -> f64 {
    let Some(utc) = chrono::DateTime::from_timestamp(anchor.floor() as i64, 0) else {
        return anchor + DAY;
    };
    let date = utc.with_timezone(&chrono::Local).date_naive();
    for offset in 0..3 {
        let Some(day) = date.checked_add_days(chrono::Days::new(offset)) else {
            continue;
        };
        let Some(base) = day.and_hms_opt(hour, 0, 0) else {
            continue;
        };
        for extra in 0..180 {
            let at = base + chrono::Duration::minutes(extra);
            let candidates = match chrono::Local.from_local_datetime(&at) {
                LocalResult::Single(x) => vec![x.timestamp()],
                LocalResult::Ambiguous(a, b) => vec![a.timestamp(), b.timestamp()],
                LocalResult::None => continue,
            };
            // Only step into the gap if the requested hour was nonexistent, not if its normal
            // instant had already passed. For a repeated hour, select the second if needed.
            if let Some(t) = candidates
                .into_iter()
                .map(|x| x as f64)
                .filter(|x| *x > anchor)
                .min_by(f64::total_cmp)
            {
                return t;
            }
            break;
        }
    }
    anchor + DAY
}
fn schedule_next(s: &V, anchor: f64, expiry: Option<f64>, just_signed: bool) -> f64 {
    let mode = txt(&s["settings"]["renew_mode"]);
    let expiry = expiry.filter(|x| x.is_finite() && *x > 0.);
    let adaptive_daily = expiry.map(|x| x - anchor <= 30. * DAY).unwrap_or(true);
    let daily =
        mode == "daily" || (!matches!(mode, "before_1_day" | "before_3_days") && adaptive_daily);
    let next = if daily {
        s["settings"]["renew_hour"]
            .as_u64()
            .filter(|x| *x <= 23)
            .map(|h| next_local_hour(anchor, h as u32))
            .unwrap_or(anchor + DAY)
    } else if let Some(exp) = expiry {
        let threshold = if mode == "before_1_day" {
            DAY
        } else {
            3. * DAY
        };
        if mode == "adaptive" {
            (exp - threshold).max(anchor + DAY)
        } else {
            exp - threshold
        }
    } else {
        anchor + DAY
    };
    // A very short profile should not be scheduled after expiry. After a successful signing
    // tolerate pathological data with a minimum interval instead of a tight renewal loop.
    let safe = expiry
        .map(|e| if e > anchor { next.min(e - 60.) } else { next })
        .unwrap_or(next);
    if just_signed {
        safe.max(anchor + 60.)
    } else {
        safe
    }
}
fn patch_settings(c: &Config, s: &mut V, args: &[String]) -> Result<V> {
    let mut next = s["settings"].clone();
    if !next.is_object() {
        next = json!({})
    }
    let old = settings_json(c, s);
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        i += 1;
        match flag {
            "--json" => {}
            "--language" => {
                let v = args.get(i).context("Missing language")?;
                i += 1;
                if !matches!(v.as_str(), "system" | "ru" | "en" | "de" | "es" | "fr") {
                    bail!("Language must be system, ru, en, de, es or fr")
                }
                next["language"] = json!(v);
            }
            "--renew-mode" => {
                let v = args.get(i).context("Missing renewal mode")?;
                i += 1;
                if !matches!(
                    v.as_str(),
                    "adaptive" | "daily" | "before_3_days" | "before_1_day"
                ) {
                    bail!("Unknown renewal mode")
                }
                next["renew_mode"] = json!(v);
            }
            "--renew-hour" => {
                let v = args.get(i).context("Missing renewal hour")?;
                i += 1;
                next["renew_hour"] = if v == "none" {
                    V::Null
                } else {
                    let h: u32 = v.parse().context("Renew hour must be 0..23 or none")?;
                    if h > 23 {
                        bail!("Renew hour must be 0..23 or none")
                    }
                    json!(h)
                };
            }
            "--apps-dir" => {
                let v = args.get(i).context("Missing directory")?;
                i += 1;
                next["apps_dir"] = json!(validate_apps_dir(c, Path::new(v))?);
            }
            "--reset-apps-dir" => {
                next.as_object_mut().unwrap().remove("apps_dir");
            }
            _ => bail!("Unknown settings option: {flag}"),
        }
    }
    // Validate the entire patch before mutating state. Only settings fields provided above change.
    let mut out = s.clone();
    out["settings"] = next;
    let new = settings_json(c, &out);
    let t = now();
    if old["renew_mode"] != new["renew_mode"] || old["renew_hour"] != new["renew_hour"] {
        for (id, d) in entries(&out["devices"]) {
            for (bid, r) in entries(&d["apps"]) {
                if !r["removed_at"].is_null() || txt(&r["version"]).is_empty() {
                    continue;
                }
                let anchor = r["last_success_at"]
                    .as_f64()
                    .filter(|x| *x > 0. && *x <= t)
                    .or_else(|| {
                        if matches!(txt(&r["last_result"]), "ok" | "renewed" | "adopted") {
                            r["last_attempt"].as_f64().filter(|x| *x > 0. && *x <= t)
                        } else {
                            None
                        }
                    })
                    .or_else(|| r["installed_at"].as_f64().filter(|x| *x > 0. && *x <= t))
                    .unwrap_or(t);
                let due = schedule_next(&out, anchor, r["profile_expiry"].as_f64(), false);
                out["devices"][&id]["apps"][&bid]["next_refresh"] = json!(due);
            }
        }
    }
    // A confirmation for a previous watched folder must never authorize a file in a new folder.
    // Preserve the abandoned queue information as history, but require confirmation in the new queue.
    let old_path = PathBuf::from(txt(&old["apps_dir"]));
    let new_path = PathBuf::from(txt(&new["apps_dir"]));
    let same = old_path == new_path
        || fs::canonicalize(&old_path)
            .ok()
            .zip(fs::canonicalize(&new_path).ok())
            .is_some_and(|(a, b)| a == b);
    if !same {
        if !out["approvals"].as_object().is_some_and(|m| m.is_empty())
            || !out["pending"].as_object().is_some_and(|m| m.is_empty())
            || !out["dismissed"].as_object().is_some_and(|m| m.is_empty())
        {
            let history = json!({"at":t,"apps_dir":old_path,"approvals":out["approvals"],"pending":out["pending"],"dismissed":out["dismissed"]});
            if !out["folder_queue_history"].is_array() {
                out["folder_queue_history"] = json!([]);
            }
            out["folder_queue_history"]
                .as_array_mut()
                .unwrap()
                .push(history);
        }
        for k in ["approvals", "pending", "dismissed"] {
            out[k] = json!({});
        }
    }
    if out != *s {
        c.save(&out)?;
        *s = out;
    }
    Ok(settings_json(c, s))
}
fn envpath(k: &str, d: PathBuf) -> PathBuf {
    env::var_os(k).map(PathBuf::from).unwrap_or(d)
}
impl Config {
    fn new() -> Result<Self> {
        let user = dirs::home_dir().context("Home directory unavailable")?;
        let home = envpath("MILOADLY_HOME", user.join("MiLoadly"));
        let home = if home.is_absolute() {
            home
        } else {
            env::current_dir()?.join(home)
        };
        let state = home.join("State");
        let exe = env::current_exe()?;
        let project = exe.parent().context("Executable path unavailable")?;
        let suffix = env::consts::EXE_SUFFIX;
        let engine = envpath(
            "MILOADLY_ENGINE_CLI",
            project
                .join("engine/bin")
                .join(format!("sidelight-cli{suffix}")),
        );
        let probe = envpath(
            "MILOADLY_ENGINE_PROBE",
            project
                .join("engine/bin")
                .join(format!("miloadly-probe{suffix}")),
        );
        let default_sl = if cfg!(windows) {
            envpath("APPDATA", user.join("AppData/Roaming")).join("Sidelight")
        } else {
            envpath("XDG_CONFIG_HOME", user.join(".config")).join("Sidelight")
        };
        let default_log = if cfg!(target_os = "macos") {
            user.join("Library/Logs/MiLoadly.log")
        } else {
            state.join("MiLoadly.log")
        };
        let c = Self {
            apps: home.join("Apps"),
            library: home.join("Library"),
            icons: state.join("icons"),
            tmp: state.join("tmp"),
            log: envpath("MILOADLY_LOG", default_log),
            sidelight: envpath("MILOADLY_SIDELIGHT_DIR", default_sl),
            state,
            home,
            engine,
            probe,
            exe,
            user,
        };
        for d in [&c.home, &c.apps, &c.state, &c.library, &c.icons, &c.tmp] {
            fs::create_dir_all(d)?;
        }
        for d in [&c.state, &c.library] {
            private(d, 0o700);
        }
        Ok(c)
    }
    fn lock(&self) -> Result<File> {
        let f = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(self.state.join("run.lock"))?;
        f.lock()?;
        Ok(f)
    }
    fn load(&self) -> Result<V> {
        let p = self.state.join("state.json");
        let mut s = match fs::read(&p) {
            Ok(b) => serde_json::from_slice::<V>(&b)
                .context("State damaged: refusing to overwrite; repair state.json first")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
            Err(e) => return Err(e.into()),
        };
        if !s.is_object() {
            bail!("State must be a JSON object")
        }
        let def = json!({"version":1,"devices":{},"notes":{},"approvals":{},"dismissed":{},"pending":{},"auto_renew":true,"auto_update":false,"account_usage":{},"device_contents":{},"settings":{}});
        for (k, v) in def.as_object().unwrap() {
            if s.get(k).is_none() {
                s[k] = v.clone()
            }
        }
        for k in [
            "devices",
            "notes",
            "approvals",
            "dismissed",
            "pending",
            "account_usage",
            "device_contents",
            "settings",
        ] {
            if !s[k].is_object() {
                bail!("Invalid state field: {k}")
            }
        }
        Ok(s)
    }
    fn save(&self, s: &V) -> Result<()> {
        write_json(&self.state.join("state.json"), s)
    }
    fn log(&self, message: &str) {
        if let Some(p) = self.log.parent() {
            let _ = fs::create_dir_all(p);
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&self.log) {
            let _ = writeln!(
                f,
                "{} {message}",
                chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
            );
        }
    }
    fn account_data(&self) -> V {
        read_json(&self.sidelight.join("accounts.json")).unwrap_or(json!({}))
    }
    fn accounts(&self) -> (Vec<V>, Option<String>) {
        let d = self.account_data();
        let selected = d["selected_account"].as_str().map(str::to_owned);
        let list=entries(&d["accounts"]).into_iter().map(|(email,a)|{let team=txt(&a["team_id"]);let team=if is_team(team){team}else{""};json!({"email":email,"team":team,"selected":selected.as_deref()==Some(email.as_str())})}).collect();
        (list, selected)
    }
    fn command(&self, which: &Path, args: &[String]) -> Command {
        let mut c = Command::new(which);
        c.args(args)
            .env("NO_COLOR", "1")
            .env("SIDELIGHT_MACHINE_NAME", machine_name());
        c
    }
    fn run(&self, which: &Path, args: &[String], timeout: u64) -> Result<(bool, String)> {
        let out = tempfile::tempfile()?;
        let err = tempfile::tempfile()?;
        let mut child = self
            .command(which, args)
            .stdin(Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(err.try_clone()?)
            .spawn()
            .with_context(|| format!("Cannot run {}", which.display()))?;
        let start = Instant::now();
        loop {
            if let Some(status) = child.try_wait()? {
                let mut out = out;
                out.rewind()?;
                let mut stdout = String::new();
                out.take(64 * 1024 * 1024).read_to_string(&mut stdout)?;
                if status.success() {
                    return Ok((true, stdout));
                }
                let mut err = err;
                err.rewind()?;
                let mut stderr = String::new();
                let _ = err.take(65536).read_to_string(&mut stderr);
                return Ok((false, format!("{stdout}\n{stderr}")));
            }
            if start.elapsed() > Duration::from_secs(timeout) {
                let _ = child.kill();
                let _ = child.wait();
                bail!("Command timed out")
            }
            thread::sleep(Duration::from_millis(12));
        }
    }
    fn probe_json(&self, args: &[String], timeout: u64) -> Option<V> {
        let (ok, out) = self.run(&self.probe, args, timeout).ok()?;
        if !ok {
            return None;
        }
        let v = serde_json::from_str(out.trim()).or_else(|_| {
            out.lines()
                .rev()
                .find_map(|l| serde_json::from_str(l).ok())
                .ok_or_else(|| anyhow!("No JSON"))
        });
        v.ok()
    }
    fn devices(&self) -> Vec<V> {
        self.probe_json(&strs(&["devices"]), 15)
            .as_ref()
            .map(arr)
            .cloned()
            .unwrap_or_default()
    }
    fn switch(&self, email: &str) -> Result<()> {
        let (accounts, _) = self.accounts();
        if !accounts.iter().any(|a| txt(&a["email"]) == email) {
            bail!("Apple ID not found")
        }
        let (ok, out) = self.run(&self.engine, &strs(&["account", "switch", email]), 30)?;
        if !ok {
            bail!("Account switch failed: {out}")
        }
        Ok(())
    }
}
fn private(p: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(p, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (p, mode);
    }
}
fn machine_name() -> String {
    let h = env::var("MILOADLY_MACHINE_NAME")
        .or_else(|_| env::var("COMPUTERNAME"))
        .or_else(|_| env::var("HOSTNAME"))
        .or_else(|_| {
            Command::new("hostname")
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .map_err(|_| env::VarError::NotPresent)
        })
        .unwrap_or_else(|_| "Desktop".into());
    format!(
        "MiLoadly {}",
        safe(h.trim().split('.').next().unwrap_or("Desktop"))
            .chars()
            .take(28)
            .collect::<String>()
    )
}
fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
fn fmt_time(t: f64) -> String {
    if t <= 0. {
        return "—".into();
    }
    chrono::DateTime::from_timestamp(t as i64, 0)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}
fn human_left(sec: f64) -> String {
    if sec <= 0. {
        "срок истёк".into()
    } else if sec < 3600. {
        format!("{} мин", (sec / 60.).floor().max(1.) as i64)
    } else if sec < DAY {
        format!("{} ч", (sec / 3600.).round().max(1.) as i64)
    } else {
        format!("{} дн.", (sec / DAY).floor() as i64)
    }
}
fn read_json(p: &Path) -> Result<V> {
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
fn write_json(p: &Path, v: &V) -> Result<()> {
    let dir = p.parent().context("No parent directory")?;
    fs::create_dir_all(dir)?;
    let mut f = NamedTempFile::new_in(dir)?;
    private(f.path(), 0o600);
    serde_json::to_writer_pretty(f.as_file_mut(), v)?;
    f.as_file_mut().sync_all()?;
    f.persist(p).map_err(|e| e.error)?;
    Ok(())
}
fn txt(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
fn num(v: &V) -> f64 {
    v.as_f64().unwrap_or(0.)
}
fn flag(v: &V, default: bool) -> bool {
    v.as_bool().unwrap_or(default)
}
fn arr(v: &V) -> &Vec<V> {
    static EMPTY: Vec<V> = Vec::new();
    v.as_array().unwrap_or(&EMPTY)
}
fn entries(v: &V) -> Dict {
    v.as_object()
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}
fn strs(a: &[&str]) -> Vec<String> {
    a.iter().map(|x| x.to_string()).collect()
}
fn remove(v: &mut V, k: &str) {
    if let Some(m) = v.as_object_mut() {
        m.remove(k);
    }
}
fn safe(s: &str) -> String {
    let x: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(100)
        .collect();
    let x = x.trim_matches('.');
    if x.is_empty() {
        "unnamed".into()
    } else {
        x.into()
    }
}
fn is_team(s: &str) -> bool {
    s.len() == 10
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}
fn digest(p: &Path) -> Result<String> {
    let mut f = File::open(p)?;
    let mut hasher = Sha256::new();
    let mut b = vec![0; 1024 * 1024];
    loop {
        let n = f.read(&mut b)?;
        if n == 0 {
            break;
        }
        hasher.update(&b[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}
fn version_key(s: &str) -> Vec<(u8, u64, String)> {
    s.trim()
        .split(['.', '-', '_'])
        .flat_map(|x| {
            let n = x.bytes().take_while(|b| b.is_ascii_digit()).count();
            let mut r = vec![];
            if n > 0 {
                r.push((1, x[..n].parse().unwrap_or(u64::MAX), String::new()))
            }
            if n < x.len() {
                r.push((0, 0, x[n..].to_string()))
            }
            r
        })
        .collect()
}
fn matches_version(v: &str, version: &str, build: &str) -> bool {
    let p: Vec<_> = v.split_whitespace().collect();
    if p.len() >= 2 {
        version_key(p[0]) == version_key(build) && version_key(p[1]) == version_key(version)
    } else {
        version_key(v) == version_key(version) || version_key(v) == version_key(build)
    }
}
fn newer(v: &str, version: &str, build: &str) -> bool {
    let p: Vec<_> = v.split_whitespace().collect();
    if p.len() >= 2 {
        (version_key(p[1]), version_key(p[0])) > (version_key(version), version_key(build))
    } else {
        version_key(v) > version_key(version)
    }
}
fn ipa_info(p: &Path) -> Result<V> {
    let mut z = zip::ZipArchive::new(File::open(p)?)?;
    let members: Vec<_> = z
        .file_names()
        .filter(|n| {
            let a: Vec<_> = n.split('/').collect();
            a.len() == 3 && a[0] == "Payload" && a[1].ends_with(".app") && a[2] == "Info.plist"
        })
        .map(str::to_owned)
        .collect();
    if members.len() != 1 {
        bail!("IPA must contain one main app")
    }
    let path = &members[0];
    let mut bytes = Vec::new();
    let f = z.by_name(path)?;
    if f.size() > 2 * 1024 * 1024 {
        bail!("Info.plist too large")
    }
    f.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    let v = plist::Value::from_reader(std::io::Cursor::new(bytes))?;
    let d = v.as_dictionary().context("Invalid Info.plist")?;
    let s = |k: &str| -> String {
        d.get(k)
            .map(|x| {
                x.as_string()
                    .map(str::to_owned)
                    .or_else(|| x.as_unsigned_integer().map(|n| n.to_string()))
                    .unwrap_or_default()
            })
            .unwrap_or_default()
    };
    let bid = s("CFBundleIdentifier");
    if bid.len() > 255
        || bid
            .split('.')
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
    {
        bail!("Invalid bundle identifier")
    }
    let mut name = s("CFBundleDisplayName");
    if name.is_empty() {
        name = s("CFBundleName")
    }
    if name.is_empty() {
        name = bid.clone()
    }
    let v = s("CFBundleShortVersionString");
    let b = s("CFBundleVersion");
    Ok(
        json!({"path":p,"bundle_id":bid,"name":name,"version":if v.is_empty(){"0".into()}else{v},"build":if b.is_empty(){"0".into()}else{b},"executable":s("CFBundleExecutable"),"team":"","app_prefix":path.trim_end_matches("Info.plist")}),
    )
}
fn signed_info(p: &Path) -> Result<(String, String, f64)> {
    let info = ipa_info(p)?;
    let mut z = zip::ZipArchive::new(File::open(p)?)?;
    let mut bytes = Vec::new();
    let f = z.by_name(&format!(
        "{}embedded.mobileprovision",
        txt(&info["app_prefix"])
    ))?;
    if f.size() > 16 * 1024 * 1024 {
        bail!("Profile too large")
    }
    f.take(16 * 1024 * 1024).read_to_end(&mut bytes)?;
    let a = bytes
        .windows(5)
        .position(|x| x == b"<?xml")
        .context("Profile XML missing")?;
    let b = bytes
        .windows(8)
        .rposition(|x| x == b"</plist>")
        .context("Profile XML missing")?
        + 8;
    if b < a {
        bail!("Invalid profile")
    }
    let pl = plist::Value::from_reader(std::io::Cursor::new(&bytes[a..b]))?;
    let d = pl.as_dictionary().context("Invalid profile")?;
    let team = d
        .get("TeamIdentifier")
        .and_then(|v| v.as_array())
        .and_then(|v| v.first())
        .and_then(|v| v.as_string())
        .unwrap_or("")
        .to_string();
    let expiry = d
        .get("ExpirationDate")
        .and_then(|v| v.as_date())
        .map(|d| {
            SystemTime::from(d)
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64()
        })
        .context("Profile expiry unavailable")?;
    Ok((txt(&info["bundle_id"]).into(), team, expiry))
}
fn signature(m: &fs::Metadata) -> V {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        json!([
            m.dev(),
            m.ino(),
            m.len(),
            (m.mtime() as i128 * 1_000_000_000 + m.mtime_nsec() as i128) as i64,
            (m.ctime() as i128 * 1_000_000_000 + m.ctime_nsec() as i128) as i64
        ])
    }
    #[cfg(not(unix))]
    {
        use std::os::windows::fs::MetadataExt;
        json!([m.file_size(), m.last_write_time(), m.creation_time()])
    }
}
fn scan(c: &Config) -> Result<Dict> {
    let state = c.load()?;
    let mut best = scan_local(c, &state)?;
    mi::merge(&state, &mut best);
    Ok(best)
}
fn scan_local(c: &Config, state: &V) -> Result<Dict> {
    let apps = configured_apps_dir(c, state);
    if let Err(e) = validate_apps_dir(c, &apps) {
        c.log(&format!("Watched folder unavailable: {e}"));
        return Ok(Dict::new());
    }
    let cachep = c.state.join("ipa-index.json");
    let old = read_json(&cachep).unwrap_or(json!({}));
    let mut cache = json!({});
    let mut best: Dict = Dict::new();
    for e in walkdir::WalkDir::new(&apps)
        .follow_links(false)
        .into_iter()
        .filter_map(|x| x.ok())
    {
        let p = e.path();
        if !e.file_type().is_file()
            || p.extension()
                .and_then(|x| x.to_str())
                .map(|x| !x.eq_ignore_ascii_case("ipa"))
                .unwrap_or(true)
        {
            continue;
        }
        let ps = p.to_string_lossy().to_string();
        let m = fs::metadata(p)?;
        let sig = signature(&m);
        let mut info = if cfg!(unix) && old[&ps]["signature"] == sig && old[&ps]["info"].is_object()
        {
            old[&ps]["info"].clone()
        } else {
            match ipa_info(p) {
                Ok(mut i) => {
                    i["sha256"] = json!(digest(p)?);
                    i["mtime"] = json!(
                        m.modified()
                            .ok()
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .map(|d| d.as_secs_f64())
                            .unwrap_or(0.)
                    );
                    i
                }
                Err(e) => {
                    c.log(&format!("Invalid IPA {}: {e}", p.display()));
                    continue;
                }
            }
        };
        if signature(&fs::metadata(p)?) != sig {
            continue;
        }
        // Cache entries are only useful after valid parsing. Never use cached identity for file signing without rehashing.
        info["path"] = json!(ps);
        cache[&ps] = json!({"signature":sig,"info":info});
        let bid = txt(&info["bundle_id"]).to_string();
        if bid.is_empty() {
            continue;
        }
        let key = |i: &V| {
            (
                version_key(txt(&i["version"])),
                version_key(txt(&i["build"])),
            )
        };
        if best
            .get(&bid)
            .map(|o| {
                key(&info) > key(o)
                    || (key(&info) == key(o) && num(&info["mtime"]) > num(&o["mtime"]))
            })
            .unwrap_or(true)
        {
            best.insert(bid, info);
        }
    }
    if cache != old {
        write_json(&cachep, &cache)?
    }
    Ok(best)
}
fn add(c: &Config, paths: &[String]) -> Result<i32> {
    if paths.is_empty() {
        bail!("Choose at least one IPA")
    }
    let apps = configured_apps_dir(c, &c.load()?);
    validate_apps_dir(c, &apps)?;
    let mut bad = false;
    for raw in paths {
        let res = (|| -> Result<()> {
            let src = Path::new(raw);
            let sig = signature(&fs::metadata(src)?);
            let mut f = NamedTempFile::new_in(&apps)?;
            std::io::copy(&mut File::open(src)?, &mut f)?;
            f.as_file().sync_all()?;
            if signature(&fs::metadata(src)?) != sig {
                bail!("IPA still being written")
            }
            let i = ipa_info(f.path())?;
            let d = digest(f.path())?;
            let bid = format!("{:x}", Sha256::digest(txt(&i["bundle_id"]).as_bytes()));
            let dest = apps.join(format!(
                "{}-{}-{}-{}-{}.ipa",
                safe(txt(&i["name"])).chars().take(35).collect::<String>(),
                safe(txt(&i["version"]))
                    .chars()
                    .take(20)
                    .collect::<String>(),
                safe(txt(&i["build"])).chars().take(20).collect::<String>(),
                &bid[..10],
                &d[..16]
            ));
            if !dest.exists() || digest(&dest)? != d {
                f.persist(&dest).map_err(|x| x.error)?;
                private(&dest, 0o600)
            }
            println!("Добавлено в очередь: {}", dest.display());
            Ok(())
        })();
        if let Err(e) = res {
            eprintln!("Не добавлено {raw}: {e:#}");
            bad = true
        }
    }
    Ok(if bad { 2 } else { 0 })
}
fn decision(i: &V) -> String {
    format!(
        "{}|{}|{}",
        txt(&i["version"]),
        txt(&i["build"]),
        txt(&i["sha256"])
    )
}
fn library(c: &Config, i: &V) -> Result<PathBuf> {
    if i["mi_app"].is_string() {
        return mi::retained(c, i);
    }
    let sha = txt(&i["sha256"]);
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("Invalid IPA digest")
    }
    let dest = c
        .library
        .join(safe(txt(&i["bundle_id"])))
        .join(format!(
            "{}_{}",
            safe(txt(&i["version"])),
            safe(txt(&i["build"]))
        ))
        .join(sha)
        .join("app.ipa");
    fs::create_dir_all(dest.parent().unwrap())?;
    if dest.exists() && digest(&dest)? == sha {
        return Ok(dest);
    }
    let mut f = NamedTempFile::new_in(dest.parent().unwrap())?;
    std::io::copy(&mut File::open(txt(&i["path"]))?, &mut f)?;
    f.as_file().sync_all()?;
    if digest(f.path())? != sha {
        bail!("IPA changed since confirmation")
    };
    f.persist(&dest).map_err(|e| e.error)?;
    private(&dest, 0o600);
    Ok(dest)
}
fn icon_bytes(c: &Config, data: &[u8]) -> String {
    if data.len() < 8 || data.len() > 8 * 1024 * 1024 || &data[..8] != b"\x89PNG\r\n\x1a\n" {
        return "".into();
    }
    let p = c.icons.join(format!("{:x}.png", Sha256::digest(data)));
    if !p.exists() {
        let _ = fs::write(&p, data);
    }
    p.to_string_lossy().into()
}
fn ipa_icon(c: &Config, p: &str) -> String {
    (|| -> Result<String> {
        let mut z = zip::ZipArchive::new(File::open(p)?)?;
        let mut names: Vec<_> = z
            .file_names()
            .filter(|n| {
                let a: Vec<_> = n.split('/').collect();
                a.len() == 3
                    && a[0] == "Payload"
                    && a[1].ends_with(".app")
                    && a[2].to_lowercase().contains("icon")
                    && a[2].to_lowercase().ends_with(".png")
            })
            .map(str::to_owned)
            .collect();
        names.sort();
        for name in names.iter().rev() {
            let f = z.by_name(name)?;
            if f.size() > 8 * 1024 * 1024 {
                continue;
            };
            let mut bytes = vec![];
            f.take(8 * 1024 * 1024).read_to_end(&mut bytes)?;
            let icon = icon_bytes(c, &bytes);
            if !icon.is_empty() {
                return Ok(icon);
            }
        }
        Ok("".into())
    })()
    .unwrap_or_default()
}
fn installed(c: &Config, d: &str, ids: &BTreeSet<String>) -> Option<Dict> {
    let mut args = strs(&["installed", "--udid", d]);
    for bid in ids {
        args.extend(strs(&["--bundle", bid]));
    }
    let v = c.probe_json(&args, 90)?;
    if !v["errors"].as_array().is_some_and(|x| x.is_empty()) {
        return None;
    }
    let a = entries(&v["apps"]);
    if !ids.iter().all(|i| a.contains_key(i)) {
        return None;
    }
    Some(a)
}
fn find_install(bid: &str, rec: &V, m: &Dict) -> Option<(String, String)> {
    for id in [txt(&rec["signed_bundle_id"]), bid] {
        if let Some(v) = m.get(id).and_then(V::as_str) {
            if !v.is_empty() {
                return Some((id.into(), v.into()));
            }
        }
    }
    let prefix = format!("{bid}.");
    m.iter().find_map(|(id, v)| {
        let a = id.strip_prefix(&prefix)?;
        let v = v.as_str()?;
        if is_team(a) && !v.is_empty() {
            Some((id.clone(), v.into()))
        } else {
            None
        }
    })
}
fn state_record(s: &mut V, id: &str, name: &str) {
    if !s["devices"][id].is_object() {
        s["devices"][id] = json!({"name":name,"apps":{}})
    }
    s["devices"][id]["name"] = json!(name);
    if !s["devices"][id]["apps"].is_object() {
        s["devices"][id]["apps"] = json!({})
    }
}
fn refresh_contents(c: &Config, s: &mut V, id: &str, force: bool, t: f64) -> bool {
    let old = s["device_contents"][id].clone();
    if !force && old.is_object() && t - num(&old["at"]) < 30. {
        return false;
    }
    let Some(data) = c.probe_json(&strs(&["contents", "--udid", id]), 50) else {
        return false;
    };
    if !data["apps"].is_array() {
        return false;
    }
    let apps:Vec<V>=arr(&data["apps"]).iter().filter_map(|a|{
       let bid=txt(&a["bundle_id"]);if bid.is_empty(){return None}
       let icon=STANDARD.decode(txt(&a["icon_base64"])).ok().map(|b|icon_bytes(c,&b)).unwrap_or_default();
       Some(json!({"bundle_id":bid,"name":if txt(&a["name"]).is_empty(){bid}else{txt(&a["name"])},"version":txt(&a["version"]),"profile_expiry":a["profile_expiry"],"icon":icon}))
    }).collect();
    s["device_contents"][id] = json!({"at":t,"model":data["model"],"system":data["system"],"developer_mode":data["developer_mode"],"apps":apps,"profiles_count":arr(&data["profiles"]).len()});
    // Successful contents list is authoritative, unlike a locked/unavailable phone. The per-bundle
    // installed probe is still preferred below because this list only contains sideloaded apps.
    true
}
fn query_for(c: &Config, s: &V, id: &str, watched: &Dict) -> Option<Dict> {
    let (accounts, _) = c.accounts();
    let teams: Vec<_> = accounts
        .iter()
        .map(|a| txt(&a["team"]))
        .filter(|x| is_team(x))
        .collect();
    let mut ids: BTreeSet<String> = watched.keys().cloned().collect();
    let managed = entries(&s["devices"][id]["apps"]);
    ids.extend(managed.keys().cloned());
    let originals: Vec<_> = ids.iter().cloned().collect();
    for bid in originals {
        for team in &teams {
            ids.insert(format!("{bid}.{team}"));
        }
    }
    for r in managed.values() {
        let v = txt(&r["signed_bundle_id"]);
        if !v.is_empty() {
            ids.insert(v.to_string());
        }
    }
    if ids.is_empty() {
        return Some(Dict::new());
    }
    installed(c, id, &ids)
}
fn reconcile(c: &Config, s: &mut V, id: &str, m: &Dict, t: f64) {
    let managed = entries(&s["devices"][id]["apps"]);
    for (bid, rec) in managed {
        let found = find_install(&bid, &rec, m);
        if found.is_none() && m.contains_key(&bid) {
            if rec["removed_at"].is_null() {
                s["devices"][id]["apps"][&bid]["removed_at"] = json!(t);
                c.log(&format!("[{id}] app removed from device: {bid}"));
            }
            // prune stale installed list for this confirmed missing ID (unmanaged entries come from fresh contents)
            if let Some(apps) = s["device_contents"][id]["apps"].as_array_mut() {
                apps.retain(|a| {
                    let a = txt(&a["bundle_id"]);
                    a != bid
                        && a != txt(&rec["signed_bundle_id"])
                        && !a.strip_prefix(&format!("{bid}.")).is_some_and(is_team)
                });
            }
        } else if found.is_some() {
            remove(&mut s["devices"][id]["apps"][&bid], "removed_at");
        }
    }
    s["devices"][id]["verified_at"] = json!(t);
}
fn refresh_usage(c: &Config, s: &mut V, t: f64, force: bool) {
    let (_, Some(email)) = c.accounts() else {
        return;
    };
    let old = &s["account_usage"][&email];
    if !force && old.is_object() && t - num(&old["fetched_at"]) < 900. {
        return;
    }
    let args = strs(&[
        "account",
        "--config-dir",
        &c.sidelight.to_string_lossy(),
        "--email",
        &email,
    ]);
    let Some(data) = c.probe_json(&args, 45) else {
        if s["account_usage"][&email].is_object() {
            s["account_usage"][&email]["error"] = json!("Apple не ответил")
        }
        return;
    };
    let free = flag(&data["is_free"], true);
    let mut certs = vec![];
    let mut per: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for x in arr(&data["certificates"]) {
        let exp = num(&x["expires"]);
        if exp <= t {
            continue;
        };
        let name = if txt(&x["type"]["name"]).is_empty() {
            "Development"
        } else {
            txt(&x["type"]["name"])
        };
        let limit = x["type"]["max_active"].as_i64().unwrap_or(2);
        let z = per.entry(name.into()).or_insert((0, 0));
        z.0 += 1;
        z.1 = z.1.max(limit);
        certs.push(json!({"name":txt(&x["name"]),"machine_name":txt(&x["machine_name"]),"type":name,"max_active":limit,"expires":exp}));
    }
    let types:Vec<_>=per.iter().map(|(name,(active,limit))|json!({"name":name,"active":active,"limit":limit,"free":(limit-active).max(0)})).collect();
    let lim: i64 = per.values().map(|v| v.1).sum();
    let certcount = certs.len() as i64;
    let devices:Vec<_>=arr(&data["devices"]).iter().filter_map(|d|{let exp=d["expires"].as_f64();if exp.is_some_and(|x|x<=t){return None}Some(json!({"name":txt(&d["name"]),"device_class":txt(&d["device_class"]),"udid":txt(&d["udid"]),"expires":exp,"days_left":exp.map(|x|(x-t)/DAY),"expires_text":exp.map(fmt_time).unwrap_or_default()}))}).collect();
    let dl = if free { 3 } else { 100 };
    let dc = devices.len() as i64;
    let apps: Vec<_> = arr(&data["app_ids"])
        .iter()
        .map(|x| json!({"identifier":txt(&x["identifier"]),"name":txt(&x["name"])}))
        .collect();
    let al = if free { 10 } else { 0 };
    let ac = apps.len() as i64;
    s["account_usage"][&email] = json!({"email":email,"team":txt(&data["team"]),"team_name":txt(&data["team_name"]),"is_free":free,"fetched_at":t,"error":"","certificates":{"active":certcount,"limit":lim,"free":(lim-certcount).max(0),"by_type":types,"items":certs},"devices":{"active":dc,"limit":dl,"free":(dl-dc).max(0),"items":devices},"app_ids":{"active":ac,"limit":al,"free":(al-ac).max(0),"items":apps}})
}
fn binding(c: &Config, rec: &V, found_id: Option<&str>, bid: &str) -> (String, String) {
    let (accounts, selected) = c.accounts();
    let saved = txt(&rec["account"]);
    if !saved.is_empty() {
        return (saved.into(), txt(&rec["team"]).into());
    }
    let found_team = found_id
        .and_then(|id| id.strip_prefix(&format!("{bid}.")))
        .filter(|t| is_team(t))
        .unwrap_or(txt(&rec["team"]));
    if !found_team.is_empty() {
        if let Some(a) = accounts.iter().find(|a| txt(&a["team"]) == found_team) {
            return (txt(&a["email"]).into(), found_team.into());
        }
        return ("".into(), found_team.into());
    }
    let email = selected.unwrap_or_default();
    let team = accounts
        .iter()
        .find(|a| txt(&a["email"]) == email)
        .map(|a| txt(&a["team"]))
        .unwrap_or("")
        .to_string();
    (email, team)
}
fn pending(s: &mut V, bid: &str, i: &V, reason: &str, t: f64) {
    let key = decision(i);
    if txt(&s["pending"][bid]["key"]) != key {
        s["pending"][bid] = json!({"bundle_id":bid,"name":i["name"],"version":i["version"],"build":i["build"],"sha256":i["sha256"],"key":key,"reason":reason,"detected_at":t,"asked":false});
        remove(&mut s["dismissed"], bid);
    }
}
fn approve(s: &mut V, bid: &str, i: &V, scope: &Option<String>, t: f64) {
    pending(s, bid, i, "пользователь подтвердил", t);
    s["approvals"][bid] = json!({"key":decision(i),"sha256":i["sha256"],"version":i["version"],"build":i["build"],"approved_at":t,"device":scope});
    remove(&mut s["dismissed"], bid);
}
fn notify(c: &Config, title: &str, msg: &str) {
    c.log(&format!("{title}: {msg}"));
    if env::var("MILOADLY_NO_UI").as_deref() == Ok("1") {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("/usr/bin/osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
                title,
                msg,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("notify-send")
            .args([title, msg])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}
fn warnings(c: &Config, s: &mut V, t: f64) {
    for (id, d) in entries(&s["devices"]) {
        for (bid, r) in entries(&d["apps"]) {
            if !r["removed_at"].is_null() {
                continue;
            }
            let exp = num(&r["profile_expiry"]);
            if exp > 0. && exp - t <= DAY && num(&r["warned_expiry"]) != exp {
                notify(
                    c,
                    "MiLoadly",
                    &format!(
                        "{} ({}) перестанет работать — осталось {}",
                        txt(&r["name"]),
                        txt(&d["name"]),
                        human_left(exp - t)
                    ),
                );
                s["devices"][&id]["apps"][&bid]["warned_expiry"] = json!(exp)
            }
        }
    }
}
// Do not persist the signing tool's raw output: it may contain account or device details.
fn signing_failure(output: &str) -> (&'static str, bool) {
    let text = output.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    if has(&[
        "too many sign-in",
        "locked this apple id",
        "account locked",
        "invalid credentials",
        "verification code",
        "two-factor",
        "authentication failed",
        "sign in again",
        "anisettenotprovisioned",
        "no account selected",
        "not signed in",
        "authentication required",
    ]) {
        ("Проверьте вход в Apple ID", false)
    } else if has(&[
        "maximum number",
        "limit reached",
        "app id limit",
        "too many apps",
    ]) {
        ("Достигнут лимит Apple", false)
    } else if has(&[
        "pairingrefused",
        "isn't paired",
        "not paired",
        "pairing record",
        "trust this computer",
    ]) {
        ("Проверьте доверие к компьютеру на iPhone", false)
    } else if has(&[
        "invalid ipa",
        "invalid zip",
        "invalid archive",
        "not compatible",
        "no space left",
        "user cancelled",
    ]) {
        ("Не удалось подготовить IPA", false)
    } else if has(&[
        "passcode",
        "devicelocked",
        "device is locked",
        "unlock the device",
        "unlock your",
        "stayed asleep",
    ]) {
        ("Разблокируйте iPhone", true)
    } else if has(&[
        "not connected",
        "no device",
        "lockdown",
        "disconnected",
        "usbmux",
        "device not found",
    ]) || (text.contains("device ") && text.contains(" not found"))
    {
        ("Нет связи с iPhone", true)
    } else if has(&[
        "connection",
        "timed out",
        "broken pipe",
        "unreachable",
        "network",
        "noanswer",
        "serverfailed",
        "applefailed",
    ]) {
        ("Сбой соединения", true)
    } else {
        ("Не удалось установить приложение", true)
    }
}

fn retry_delay(attempt: u64) -> u64 {
    match attempt {
        0 | 1 => 8,
        2 => 20,
        3 => 45,
        4 => 90,
        _ => 300,
    }
}

fn rec_failure(
    c: &Config,
    s: &mut V,
    id: &str,
    bid: &str,
    msg: &str,
    fast: bool,
    key: &str,
) -> Result<()> {
    let rec = &mut s["devices"][id]["apps"][bid];
    if !rec.is_object() {
        *rec = json!({})
    }
    let count = if txt(&rec["retry_key"]) == key {
        rec["retry_count"].as_u64().unwrap_or(0).saturating_add(1)
    } else {
        1
    };
    let t = now();
    let delay = if fast { retry_delay(count) } else { 300 };
    rec["last_result"] = json!("error");
    rec["last_error"] = json!(msg);
    rec["last_attempt"] = json!(t);
    rec["retry_after"] = json!(t + delay as f64);
    rec["retry_key"] = json!(key);
    rec["retry_count"] = json!(count);
    c.log(&format!("Install error {bid}: {msg}. Retry in {delay}s"));
    c.save(s)
}
fn install(
    c: &Config,
    s: &mut V,
    id: &str,
    i: &V,
    t: f64,
    renew: bool,
    found_id: Option<&str>,
) -> Result<bool> {
    let bid = txt(&i["bundle_id"]);
    let rec = s["devices"][id]["apps"][bid].clone();
    let (email, team_hint) = binding(c, &rec, found_id, bid);
    let (accounts, selected) = c.accounts();
    if email.is_empty() || !accounts.iter().any(|a| txt(&a["email"]) == email) {
        rec_failure(
            c,
            s,
            id,
            bid,
            "Нужен вход в Apple ID",
            false,
            txt(&i["sha256"]),
        )?;
        return Ok(false);
    }
    let mut failure = ("Не удалось подготовить IPA", false);
    let result = (|| -> Result<(PathBuf, String, String, Option<f64>)> {
        let lib = if renew {
            let p = PathBuf::from(txt(&rec["library_ipa"]));
            if digest(&p)? != txt(&rec["ipa_sha256"]) {
                bail!("Original IPA modified")
            }
            p
        } else {
            library(c, i)?
        };
        // Explicit approval binds to SHA-256. Verify the retained source immediately before all signing.
        if digest(&lib)? != txt(&i["sha256"]) {
            bail!("IPA changed since confirmation")
        }
        let out = tempfile::Builder::new()
            .prefix("signed-")
            .suffix(".ipa")
            .tempfile_in(&c.tmp)?;
        let out_path = out.path().to_path_buf();
        // Sidelight expects to create the output itself.
        out.close()?;
        let change = selected.as_deref() != Some(&email);
        if change {
            c.switch(&email)?;
        }
        let args = strs(&[
            "sign",
            "--package",
            &lib.to_string_lossy(),
            "--apple-id",
            "--register-and-install",
            "--update",
            "--udid",
            id,
            "--output",
            &out_path.to_string_lossy(),
        ]);
        let run = c.run(&c.engine, &args, 1200);
        let restore = if change {
            selected.as_ref().map(|e| c.switch(e)).transpose()
        } else {
            Ok(None)
        };
        failure = ("Нет ответа от установщика", true);
        let (ok, output) = run?;
        if let Err(e) = restore {
            c.log(&format!("Could not restore account: {e}"))
        }
        if !ok {
            let _ = fs::remove_file(&out_path);
            failure = signing_failure(&output);
            bail!("{}", failure.0)
        }
        let signed = signed_info(&out_path);
        let _ = fs::remove_file(&out_path);
        match signed {
            Ok((signed, team, exp)) => Ok((lib, signed, team, Some(exp))),
            Err(_) => {
                // Do not invent expiry. Preserve successful install while indicating that the profile needs inspection.
                let signed = if !txt(&rec["signed_bundle_id"]).is_empty() {
                    txt(&rec["signed_bundle_id"]).into()
                } else if !team_hint.is_empty() {
                    format!("{bid}.{team_hint}")
                } else {
                    bid.into()
                };
                Ok((lib, signed, team_hint, None))
            }
        }
    })();
    let (lib, signed, team, expiry) = match result {
        Ok(x) => x,
        Err(_) => {
            rec_failure(
                c,
                s,
                id,
                bid,
                failure.0,
                failure.1 && i["mi_app"].is_string(),
                txt(&i["sha256"]),
            )?;
            return Ok(false);
        }
    };
    if !renew && i["mi_app"].is_string() {
        // Only a live device receipt can finish a phone request. A disappearing
        // Wi-Fi device is rechecked before a retry, including after a restart.
        let ids = [bid, signed.as_str(), found_id.unwrap_or_default()]
            .into_iter()
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .collect();
        let confirmed = installed(c, id, &ids)
            .and_then(|m| find_install(bid, &json!({"signed_bundle_id":signed}), &m))
            .is_some_and(|(_, v)| matches_version(&v, txt(&i["version"]), txt(&i["build"])));
        if !confirmed {
            rec_failure(
                c,
                s,
                id,
                bid,
                "Ждём подтверждения от iPhone",
                true,
                txt(&i["sha256"]),
            )?;
            return Ok(false);
        }
    }
    let next = schedule_next(s, t, expiry, true);
    let mut out = if rec.is_object() { rec } else { json!({}) };
    let fields = json!({"bundle_id":bid,"name":i["name"],"version":i["version"],"build":i["build"],"signed_bundle_id":signed,"team":team,"account":email,"profile_expiry":expiry,"next_refresh":next,"library_ipa":lib,"source_ipa":Path::new(txt(&i["path"])).file_name().unwrap_or_default().to_string_lossy(),"ipa_sha256":i["sha256"],"last_result":if renew{"renewed"}else{"ok"},"last_error":"","last_attempt":t,"last_success_at":t,"retry_after":0,"warned_expiry":0});
    for (k, v) in entries(&fields) {
        out[&k] = v
    }
    if !renew {
        out["installed_at"] = json!(t)
    }
    for k in ["removed_at", "retry_key", "retry_count", "retry_request"] {
        remove(&mut out, k)
    }
    s["devices"][id]["apps"][bid] = out;
    if !renew {
        for k in ["pending", "approvals", "dismissed"] {
            remove(&mut s[k], bid)
        }
    }
    if s["account_usage"][&email].is_object() {
        s["account_usage"][&email]["fetched_at"] = json!(0)
    }
    remove(&mut s["device_contents"], id);
    c.save(s)?;
    Ok(true)
}
fn adopt(c: &Config, s: &mut V, id: &str, bid: &str, i: &V, found_id: &str, t: f64) -> Result<()> {
    let (email, team) = binding(c, &V::Null, Some(found_id), bid);
    if email.is_empty() {
        bail!("Cannot adopt IPA signed under an unknown account")
    }
    let lib = library(c, i)?;
    // Adoption alone does not establish profile expiry; the subsequent contents probe supplies it.
    let expiry = arr(&s["device_contents"][id]["apps"])
        .iter()
        .find(|a| txt(&a["bundle_id"]) == found_id)
        .and_then(|a| a["profile_expiry"].as_f64());
    s["devices"][id]["apps"][bid] = json!({"bundle_id":bid,"name":i["name"],"version":i["version"],"build":i["build"],"signed_bundle_id":found_id,"team":team,"account":email,"installed_at":t,"profile_expiry":expiry,"next_refresh":schedule_next(s,t,expiry,true),"library_ipa":lib,"source_ipa":Path::new(txt(&i["path"])).file_name().unwrap_or_default().to_string_lossy(),"ipa_sha256":i["sha256"],"last_result":"adopted","last_error":"","last_attempt":0,"last_success_at":t,"retry_after":0,"warned_expiry":0});
    for k in ["pending", "approvals", "dismissed"] {
        remove(&mut s[k], bid)
    }
    Ok(())
}
fn due_soon(app: &V, t: f64) -> bool {
    app["profile_expiry"]
        .as_f64()
        .is_some_and(|expiry| expiry > 0. && expiry - t <= 3. * DAY)
}

fn preflight(limits: &V, device: &V, online: bool, verified: bool, login: bool, t: f64) -> V {
    let trusted = online && verified && device.is_object() && t - num(&device["at"]) < 90.;
    let limits_ok = login
        && limits["is_free"].is_boolean()
        && txt(&limits["error"]).is_empty()
        && t - num(&limits["fetched_at"]) <= 900.;
    let free = limits_ok && flag(&limits["is_free"], false);
    let slots = (trusted && free).then(|| 3usize.saturating_sub(arr(&device["apps"]).len()));
    let ids = if free {
        limits["app_ids"]["free"].as_u64()
    } else {
        None
    };
    let mut hints = vec![];
    if !online {
        hints.push("connect")
    } else if !trusted {
        hints.push("trust")
    }
    if trusted && device["developer_mode"] == false {
        hints.push("developer")
    }
    if !login {
        hints.push("login")
    } else if !limits_ok {
        hints.push("refresh")
    }
    if ids == Some(0) {
        hints.push("ids")
    }
    json!({"trusted":trusted,"slots":slots,"ids":ids,"free":free,"hints":hints})
}

fn sync(c: &Config, s: &mut V, scope: Option<&str>, renew: bool) -> Result<V> {
    sync_impl(c, s, scope, renew, false, &mut mi::Inbox::default())
}

// Expiring-only renewal never installs pending updates or changes the global renewal policy.
fn sync_impl(
    c: &Config,
    s: &mut V,
    scope: Option<&str>,
    renew: bool,
    soon_only: bool,
    inbox: &mut mi::Inbox,
) -> Result<V> {
    let t = now();
    let watched = if soon_only { Dict::new() } else { scan(c)? };
    let mut devices = c.devices();
    if let Some(id) = scope {
        devices.retain(|x| txt(&x["udid"]) == id)
    }
    let (accounts, _) = c.accounts();
    let no_login = accounts.is_empty();
    if soon_only && !no_login {
        refresh_usage(c, s, t, false)
    }
    if soon_only && (scope.is_none() || devices.len() != 1 || no_login) {
        bail!("Connect one selected device and sign in first")
    }
    let mut installs = vec![];
    let mut refreshed = vec![];
    let mut pending_names = vec![];
    devices.sort_by_key(|d| {
        !watched
            .values()
            .any(|i| inbox.take(s, txt(&d["udid"]), i).is_some())
    });
    for d in &devices {
        let id = txt(&d["udid"]);
        if id.is_empty() {
            continue;
        }
        let name = txt(&d["name"]);
        state_record(s, id, name);
        s["devices"][id]["last_seen"] = json!(t);
        s["devices"][id]["last_transport"] = d["transport"].clone();
        let query = query_for(c, s, id, &watched);
        // Keep the device connection fresh for signing. Icon and account scans
        // can take longer than the phone stays awake on Wi-Fi.
        let urgent = !no_login
            && watched.values().any(|i| {
                if !i["mi_app"].is_string() {
                    return false;
                }
                let bid = txt(&i["bundle_id"]);
                let found = query
                    .as_ref()
                    .and_then(|m| find_install(bid, &s["devices"][id]["apps"][bid], m));
                found.is_some_and(|(_, v)| {
                    !matches_version(&v, txt(&i["version"]), txt(&i["build"]))
                        && (inbox.take(s, id, i).is_some() || flag(&s["auto_update"], false))
                })
            });
        let contents_ok = !urgent && refresh_contents(c, s, id, soon_only, t);
        if soon_only && (!contents_ok || query.is_none()) {
            bail!("Unlock the selected iPhone and confirm trust")
        }
        if let Some(m) = &query {
            if !m.is_empty() || contents_ok {
                reconcile(c, s, id, m, t)
            }
        } else {
            s["devices"][id]["last_probe_failed"] = json!(t)
        }
        if no_login {
            continue;
        }
        let Some(m) = query else { continue };
        let mut skip_renew = BTreeSet::new();
        let mut ordered: Vec<_> = watched.iter().collect();
        ordered.sort_by_key(|(_, i)| inbox.take(s, id, i).is_none());
        for (bid, i) in ordered {
            let key = decision(i);
            let a = s["approvals"][bid].clone();
            let exact = txt(&a["key"]) == key;
            let target = txt(&a["device"]);
            if exact && !target.is_empty() && target != id {
                continue;
            }
            let approved = exact
                && ((!target.is_empty() && target == id)
                    || (target.is_empty() && devices.len() == 1));
            let rec = s["devices"][id]["apps"][bid].clone();
            let found = find_install(bid, &rec, &m);
            let remote = inbox.take(s, id, i);
            if i["mi_app"].is_string() {
                // A download is never an approval for a first install. Remote requests are
                // scoped to a verified installed copy, current product, version and digest.
                if !approved && found.is_none() {
                    continue;
                }
                if let Some((_, ver)) = &found {
                    if matches_version(ver, txt(&i["version"]), txt(&i["build"])) {
                        inbox.completed(remote);
                        let recovered =
                            rec["last_result"] == "error" && rec["retry_key"] == i["sha256"];
                        if (rec.is_null() && !approved) || recovered {
                            if let Some((found_id, _)) = &found {
                                if adopt(c, s, id, bid, i, found_id, t).is_ok() && recovered {
                                    for field in ["pending", "approvals", "dismissed"] {
                                        remove(&mut s[field], bid)
                                    }
                                }
                            }
                        }
                        continue;
                    }
                }
            }
            if rec.is_null() {
                if let Some((found_id, ver)) = &found {
                    if matches_version(ver, txt(&i["version"]), txt(&i["build"])) {
                        if !approved && adopt(c, s, id, bid, i, found_id, t).is_ok() {
                            skip_renew.insert(bid.clone());
                            continue;
                        }
                    }
                }
            }
            let new_request = remote
                .as_deref()
                .is_some_and(|ticket| ticket != txt(&rec["retry_request"]));
            let new_release = i["mi_app"].is_string()
                && rec["retry_key"].is_string()
                && rec["retry_key"] != i["sha256"];
            if rec.is_object()
                && num(&rec["retry_after"]) > now()
                && txt(&rec["last_result"]) == "error"
                && !new_request
                && !new_release
                && (!approved
                    || (i["mi_app"].is_string()
                        && num(&a["approved_at"]) <= num(&rec["last_attempt"])))
            {
                continue;
            }
            if let Some((_, ver)) = &found {
                if newer(ver, txt(&i["version"]), txt(&i["build"])) {
                    continue;
                }
            }
            let same = rec.is_object()
                && rec["ipa_sha256"] == i["sha256"]
                && rec["version"] == i["version"]
                && rec["build"] == i["build"];
            if found.is_some() && same && !i["mi_app"].is_string() {
                if txt(&s["pending"][bid]["key"]) == key && !exact {
                    remove(&mut s["pending"], bid);
                    remove(&mut s["dismissed"], bid)
                }
                continue;
            }
            let reason = if found.is_none() {
                "приложение не установлено на телефоне"
            } else {
                "в папке новый релиз"
            };
            pending(s, bid, i, reason, t);
            pending_names.push(format!("{} {}", txt(&i["name"]), txt(&i["version"])));
            let auto = found.is_some()
                && (remote.is_some()
                    || (flag(&s["auto_update"], false)
                        && (!i["mi_app"].is_string()
                            || (s["mi_id"]["error"] == ""
                                && (0.0..90.).contains(&(t - num(&s["mi_checked"])))))));
            if !approved && !auto {
                if txt(&s["dismissed"][bid]) != key && !flag(&s["pending"][bid]["asked"], false) {
                    s["pending"][bid]["asked"] = json!(true);
                    notify(
                        c,
                        "MiLoadly",
                        &format!(
                            "{} {} — выберите приложение для установки",
                            txt(&i["name"]),
                            txt(&i["version"])
                        ),
                    );
                }
                continue;
            }
            // No installation solely on an old/unscoped approval when multiple devices are connected.
            if let Some(ticket) = remote.as_ref() {
                let record = &mut s["devices"][id]["apps"][bid];
                if !record.is_object() {
                    *record = json!({});
                }
                record["retry_request"] = json!(ticket);
            }
            if install(
                c,
                s,
                id,
                i,
                now(),
                false,
                found.as_ref().map(|x| x.0.as_str()),
            )? {
                inbox.completed(remote);
                installs.push(format!("{name}:{} {}", txt(&i["name"]), txt(&i["version"])));
                skip_renew.insert(bid.clone());
            }
        }
        if flag(&s["auto_renew"], true) || renew {
            for (bid, r) in entries(&s["devices"][id]["apps"]) {
                if skip_renew.contains(&bid)
                    || !r["removed_at"].is_null()
                    || (!soon_only && (num(&r["next_refresh"]) > t || num(&r["retry_after"]) > t))
                {
                    continue;
                }
                let Some((found, ver)) = find_install(&bid, &r, &m) else {
                    continue;
                };
                if !matches_version(&ver, txt(&r["version"]), txt(&r["build"])) {
                    continue;
                }
                if soon_only {
                    let profile = arr(&s["device_contents"][id]["apps"])
                        .iter()
                        .find(|app| {
                            txt(&app["bundle_id"]) == found && app["profile_expiry"].is_number()
                        })
                        .unwrap_or(&r);
                    if !due_soon(profile, t) {
                        continue;
                    }
                }
                let p = Path::new(txt(&r["library_ipa"]));
                let Ok(mut i) = ipa_info(p) else { continue };
                let Ok(sha) = digest(p) else { continue };
                if txt(&r["ipa_sha256"]).is_empty() || sha != txt(&r["ipa_sha256"]) {
                    c.log(&format!("Refusing altered original IPA for {bid}"));
                    continue;
                }
                i["sha256"] = json!(sha);
                if install(c, s, id, &i, t, true, Some(&found))? {
                    refreshed.push(format!("{name}:{}", txt(&i["name"])));
                }
            }
        }
    }
    if !soon_only && !no_login {
        refresh_usage(c, s, now(), false);
    }
    warnings(c, s, t);
    c.save(s)?;
    Ok(
        json!({"devices":devices,"installed":installs,"refreshed":refreshed,"pending":pending_names,"watched":watched.keys().collect::<Vec<_>>(),"need_login":no_login}),
    )
}
fn transport(t: &str) -> String {
    if t.is_empty() {
        "не на связи".into()
    } else if t.starts_with("wifi:") {
        format!("по Wi-Fi ({})", &t[5..])
    } else if t == "wifi" {
        "по Wi-Fi".into()
    } else if t == "usb" {
        "по кабелю".into()
    } else {
        "на связи".into()
    }
}
fn expiry_fields(v: &V, t: f64) -> (Option<f64>, String) {
    let e = v.as_f64().filter(|x| *x > 0.);
    (
        e.map(|e| (e - t) / DAY),
        e.map(|e| human_left(e - t)).unwrap_or_default(),
    )
}
fn status(c: &Config, s: &V, watched: &Dict, live: &[V]) -> V {
    let t = now();
    let (accounts, selected) = c.accounts();
    let limits = selected
        .as_ref()
        .map(|x| s["account_usage"][x].clone())
        .unwrap_or(V::Null);
    let managed = entries(&s["devices"]);
    let mut known = managed.clone();
    for d in live {
        let id = txt(&d["udid"]);
        if !id.is_empty() {
            known
                .entry(id.into())
                .or_insert_with(|| json!({"name":d["name"],"apps":{}}));
        }
    }
    let mut devices = vec![];
    for (id, dev) in known {
        let online = live.iter().find(|d| txt(&d["udid"]) == id);
        let name = online
            .map(|d| txt(&d["name"]))
            .filter(|x| !x.is_empty())
            .or_else(|| dev["name"].as_str())
            .unwrap_or(&id);
        let tr = online.map(|d| txt(&d["transport"])).unwrap_or("");
        let ct = &s["device_contents"][&id];
        let contents = arr(&ct["apps"]);
        let mut matched = BTreeSet::new();
        let mut appout = vec![];
        for (bid, r) in entries(&dev["apps"]) {
            if !r["removed_at"].is_null() || txt(&r["version"]).is_empty() {
                continue;
            }
            let found = contents.iter().find(|x| {
                let a = txt(&x["bundle_id"]);
                a == bid
                    || a == txt(&r["signed_bundle_id"])
                    || a == format!("{}.{}", bid, txt(&r["team"]))
            });
            if let Some(x) = found {
                matched.insert(txt(&x["bundle_id"]).to_string());
            }
            let exp = found
                .and_then(|x| x["profile_expiry"].as_f64())
                .or(r["profile_expiry"].as_f64());
            let (days, left) = expiry_fields(&json!(exp), t);
            let mut icon = found.map(|x| txt(&x["icon"])).unwrap_or("").to_string();
            if icon.is_empty() {
                icon = ipa_icon(c, txt(&r["library_ipa"]));
            }
            appout.push(json!({"bundle_id":bid,"name":txt(&r["name"]),"version":txt(&r["version"]),"build":txt(&r["build"]),"profile_expiry":exp,"days_left":days,"left_text":left,"next_refresh":r["next_refresh"],"next_refresh_text":fmt_time(num(&r["next_refresh"])),"last_result":txt(&r["last_result"]),"last_error":txt(&r["last_error"]),"icon":icon,"managed":true,"account":txt(&r["account"])}))
        }
        for x in contents {
            let bid = txt(&x["bundle_id"]);
            if bid.is_empty() || matched.contains(bid) {
                continue;
            }
            let (days, left) = expiry_fields(&x["profile_expiry"], t);
            appout.push(json!({"bundle_id":bid,"name":txt(&x["name"]),"version":txt(&x["version"]),"build":"?","profile_expiry":x["profile_expiry"],"days_left":days,"left_text":left,"next_refresh":null,"next_refresh_text":"","last_result":"sideloaded","last_error":"","icon":txt(&x["icon"]),"managed":false,"account":""}));
        }
        let verified = online.is_some()
            && num(&dev["verified_at"]) > num(&dev["last_probe_failed"])
            && t - num(&dev["verified_at"]) < 90.;
        for app in &mut appout {
            app["expires_text"] = json!(fmt_time(num(&app["profile_expiry"])));
            app["renew_soon"] = json!(app["managed"] == true && due_soon(app, t));
        }
        appout.sort_by_key(|app| {
            app["profile_expiry"]
                .as_u64()
                .or_else(|| app["profile_expiry"].as_f64().map(|x| x as u64))
                .filter(|&x| x > 0)
                .unwrap_or(u64::MAX)
        });
        let readiness = preflight(
            &limits,
            ct,
            online.is_some(),
            verified,
            !accounts.is_empty(),
            t,
        );
        devices.push(json!({"udid":id,"name":name,"preflight":readiness,"transport":tr,"transport_label":transport(tr),"online":online.is_some(),"verified":verified,"last_verified_at":dev["verified_at"],"model":txt(&ct["model"]),"system":txt(&ct["system"]),"developer_mode":ct["developer_mode"],"sideloaded_count":if ct.is_object(){json!(contents.len())}else{V::Null},"sideloaded_limit":if flag(&limits["is_free"],true){3}else{0},"profiles_count":ct["profiles_count"],"contents_at":ct["at"],"apps":appout}));
    }
    devices.sort_by_key(|d| !flag(&d["online"], false));
    let mut pend = json!({});
    for (bid, p) in entries(&s["pending"]) {
        let key = txt(&p["key"]);
        let a = &s["approvals"][&bid];
        let st = if txt(&a["key"]) == key {
            "approved"
        } else if txt(&s["dismissed"][&bid]) == key {
            "dismissed"
        } else {
            "waiting"
        };
        pend[&bid] = json!({"bundle_id":bid,"name":txt(&p["name"]),"version":txt(&p["version"]),"build":txt(&p["build"]),"status":st,"reason":txt(&p["reason"]),"device":if st=="approved"{a["device"].clone()}else{V::Null}});
    }
    let mut apps = vec![];
    for (bid, i) in watched {
        let mut installed = vec![];
        for d in &devices {
            for x in arr(&d["apps"]) {
                if txt(&x["bundle_id"]) == bid && flag(&x["managed"], true) {
                    installed.push(json!({"udid":d["udid"],"device":d["name"],"online":d["online"],"version":x["version"],"build":x["build"],"days_left":x["days_left"],"left_text":x["left_text"]}))
                }
            }
        }
        let same = installed
            .iter()
            .any(|a| a["version"] == i["version"] && a["build"] == i["build"]);
        let st = if same {
            "installed"
        } else if !installed.is_empty() {
            "update"
        } else {
            "ready"
        };
        apps.push(json!({"bundle_id":bid,"name":i["name"],"version":i["version"],"build":i["build"],"path":i["path"],"file":Path::new(txt(&i["path"])).file_name().unwrap_or_default().to_string_lossy(),"icon":ipa_icon(c,txt(&i["path"])),"status":st,"installed":installed,"pending":pend[bid]}));
    }
    apps.sort_by_key(|a| txt(&a["name"]).to_lowercase());
    json!({"mi_id":s["mi_id"],"accounts":accounts,"selected_account":selected,"login_needed":accounts.is_empty(),"auto_renew":flag(&s["auto_renew"],true),"auto_update":flag(&s["auto_update"],false),"agent_running":agent_running(c),"gui_app_installed":true,"apps_dir":configured_apps_dir(c,s),"settings":settings_json(c,s),"limits":limits,"apps":apps,"pending":pend,"devices":devices})
}
fn agent_running(c: &Config) -> bool {
    let p = c.state.join("agent.lock");
    let Ok(f) = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(p)
    else {
        return false;
    };
    match f.try_lock() {
        Ok(()) => {
            let _ = f.unlock();
            false
        }
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(_) => false,
    }
}
fn show_limits(l: &V) {
    if l.is_null() {
        println!("Лимиты: нет данных");
        return;
    }
    println!("Лимиты {}", txt(&l["email"]));
    println!("Сертификаты подписи: {}", l["certificates"]["active"]);
    println!(
        "Устройства: {} из {}",
        l["devices"]["active"], l["devices"]["limit"]
    );
    println!(
        "App ID: {} из {}",
        l["app_ids"]["active"], l["app_ids"]["limit"]
    );
}
fn show_status(v: &V) {
    println!("MiLoadly — {}", txt(&v["apps_dir"]));
    for a in arr(&v["accounts"]) {
        println!("Apple ID: {}", txt(&a["email"]));
    }
    if flag(&v["login_needed"], false) {
        println!("Нужен вход в Apple ID");
    }
    show_limits(&v["limits"]);
    println!(
        "Автообновление приложений: {}",
        if flag(&v["auto_update"], false) {
            "включено"
        } else {
            "выключено"
        }
    );
    println!(
        "Автопродление: {}",
        if flag(&v["auto_renew"], true) {
            "включено"
        } else {
            "выключено"
        }
    );
    for d in arr(&v["devices"]) {
        println!("{} — {}", txt(&d["name"]), txt(&d["transport_label"]));
        for a in arr(&d["apps"]) {
            println!(
                "  {} {} — подпись до {} ({})",
                txt(&a["name"]),
                txt(&a["version"]),
                fmt_time(num(&a["profile_expiry"])),
                txt(&a["left_text"])
            );
        }
    }
    for a in arr(&v["apps"]) {
        println!(
            "{} {} [{}]",
            txt(&a["name"]),
            txt(&a["version"]),
            txt(&a["status"])
        );
    }
}
fn choose(w: &Dict, key: &str) -> Option<(String, V)> {
    if let Some(i) = w.get(key) {
        return Some((key.into(), i.clone()));
    }
    let k = key.to_lowercase();
    let exact: Vec<_> = w
        .iter()
        .filter(|(_, i)| txt(&i["name"]).to_lowercase() == k)
        .collect();
    if exact.len() == 1 {
        return Some((exact[0].0.clone(), exact[0].1.clone()));
    }
    let matches: Vec<_> = w
        .iter()
        .filter(|(bid, i)| {
            bid.to_lowercase().contains(&k) || txt(&i["name"]).to_lowercase().contains(&k)
        })
        .collect();
    if matches.len() == 1 {
        return Some((matches[0].0.clone(), matches[0].1.clone()));
    }
    None
}
fn agent_pass(c: &Config, once: bool) -> Result<V> {
    let mut inbox = mi::refresh(c, once).unwrap_or_else(|_| {
        c.log("Mi ID sync unavailable");
        mi::Inbox::default()
    });
    let result = {
        let _l = c.lock()?;
        if c.state.join("update-requested").is_file() {
            bail!("MiLoadly is updating; retry when finished")
        }
        let mut s = c.load()?;
        let result = sync_impl(c, &mut s, None, false, false, &mut inbox)?;
        if s["mi_session"].is_null() || s["mi_id"]["error"] == "" {
            mi::prune(c, &mut s)?;
        }
        result
    };
    if inbox.acknowledge(c).is_err() {
        c.log("Mi ID acknowledgement deferred")
    }
    Ok(result)
}
fn agent(c: &Config, once: bool) -> Result<i32> {
    if once {
        println!("{}", agent_pass(c, true)?);
        return Ok(0);
    }
    let f = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(c.state.join("agent.lock"))?;
    if f.try_lock().is_err() {
        return Ok(0);
    }
    loop {
        if c.state.join("update-requested").is_file() {
            return Ok(0);
        }
        let result = agent_pass(c, false);
        if let Err(e) = result {
            c.log(&format!("Background error: {e:#}"))
        }
        thread::sleep(Duration::from_secs(8));
    }
}
#[cfg(not(target_os = "macos"))]
fn spawn_agent(c: &Config) -> Result<()> {
    if agent_running(c) {
        return Ok(());
    }
    let mut cmd = Command::new(&c.exe);
    cmd.arg("agent")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000 | 0x00000008);
    }
    cmd.spawn()?;
    Ok(())
}
fn setup(c: &Config) -> Result<()> {
    let _migration_lock = c.lock()?;
    if c.state.join("update-requested").is_file() {
        bail!("MiLoadly is updating; retry when finished")
    }
    if !c.engine.is_file() || !c.probe.is_file() {
        bail!("Bundled signing engine unavailable")
    }
    #[cfg(target_os = "macos")]
    {
        let agents = c.user.join("Library/LaunchAgents");
        fs::create_dir_all(&agents)?;
        let path = agents.join(format!("{AGENT_LABEL}.plist"));
        let previous_plist = fs::read(&path).ok();
        if let Some(d) = c.log.parent() {
            fs::create_dir_all(d)?
        }
        let mut p = plist::Dictionary::new();
        p.insert("Label".into(), plist::Value::String(AGENT_LABEL.into()));
        p.insert(
            "ProgramArguments".into(),
            plist::Value::Array(vec![
                plist::Value::String(c.exe.to_string_lossy().into()),
                plist::Value::String("agent".into()),
            ]),
        );
        p.insert("RunAtLoad".into(), plist::Value::Boolean(true));
        p.insert(
            "StandardOutPath".into(),
            plist::Value::String(c.log.to_string_lossy().into()),
        );
        p.insert(
            "StandardErrorPath".into(),
            plist::Value::String(c.log.to_string_lossy().into()),
        );
        plist::Value::Dictionary(p).to_file_xml(&path)?;
        let uid = Command::new("/usr/bin/id").arg("-u").output()?;
        let domain = format!("gui/{}", String::from_utf8_lossy(&uid.stdout).trim());
        let _ = Command::new("/bin/launchctl")
            .args(["bootout", &format!("{domain}/{AGENT_LABEL}")])
            .output();
        let boot = Command::new("/bin/launchctl")
            .args(["bootstrap", &domain, &path.to_string_lossy()])
            .output()?;
        if !boot.status.success() {
            if let Some(old) = previous_plist {
                let _ = fs::write(&path, old);
                let _ = Command::new("/bin/launchctl")
                    .args(["bootstrap", &domain, &path.to_string_lossy()])
                    .output();
            } else {
                let _ = fs::remove_file(&path);
            }
            bail!(
                "Cannot register LaunchAgent: {}",
                String::from_utf8_lossy(&boot.stderr)
            )
        }
        let cli = c.user.join(".local/bin");
        fs::create_dir_all(&cli)?;
        let link = cli.join("miloadly");
        if fs::symlink_metadata(&link).is_ok_and(|m| m.file_type().is_symlink()) {
            let _ = fs::remove_file(&link);
        }
        if !link.exists() {
            let _ = std::os::unix::fs::symlink(&c.exe, &link);
        }
    }
    #[cfg(target_os = "linux")]
    {
        let dir = envpath("XDG_CONFIG_HOME", c.user.join(".config")).join("autostart");
        fs::create_dir_all(&dir)?;
        let exe = c
            .exe
            .to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('`', "\\`")
            .replace('$', "\\$")
            .replace('%', "%%");
        fs::write(
            dir.join("miloadly.desktop"),
            format!(
                "[Desktop Entry]\nType=Application\nName=MiLoadly Agent\nExec=\"{exe}\" agent\nTerminal=false\n"
            ),
        )?;
        spawn_agent(c)?;
    }
    #[cfg(windows)]
    {
        let command = format!("\"{}\" agent", c.exe.display());
        let st = Command::new("reg.exe")
            .args([
                "add",
                "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                "/v",
                "MiLoadlyAgent",
                "/t",
                "REG_SZ",
                "/d",
                &command,
                "/f",
            ])
            .output()?;
        if !st.status.success() {
            bail!("Could not register login agent")
        };
        spawn_agent(c)?;
    }
    Ok(())
}
fn refresh_status(c: &Config, s: &mut V, watched: &Dict, live: &[V], full: bool) {
    if full {
        refresh_usage(c, s, now(), true)
    }
    let t = now();
    for d in live {
        let id = txt(&d["udid"]);
        if id.is_empty() {
            continue;
        }
        state_record(s, id, txt(&d["name"]));
        s["devices"][id]["last_seen"] = json!(t);
        s["devices"][id]["last_transport"] = d["transport"].clone();
        // Authoritative per-bundle refresh; offline/locked does not imply deletion.
        let contents_ok = refresh_contents(c, s, id, full, t);
        if full || t - num(&s["devices"][id]["verified_at"]) > 30. {
            if let Some(m) = query_for(c, s, id, watched) {
                if !m.is_empty() || contents_ok {
                    reconcile(c, s, id, &m, t)
                }
            } else {
                s["devices"][id]["last_probe_failed"] = json!(t)
            }
        }
    }
}
fn run_cli() -> Result<i32> {
    let a: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = a.first().map(String::as_str) else {
        bail!("MiLoadly: choose a command; see --help")
    };
    if cmd == "--version" || cmd == "-V" {
        println!("miloadly {}", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }
    if cmd == "--help" || cmd == "-h" {
        println!(
            "miloadly [mi-login (JSON stdin) | mi-logout | status --json --refresh | settings --json [--language system|ru|en|de|es|fr] [--renew-mode adaptive|daily|before_3_days|before_1_day] [--renew-hour 0..23|none] [--apps-dir PATH|--reset-apps-dir] | limits --json | add FILES... | install/approve APP [--device UDID] | pending | dismiss APP | renew [APP] | renew-soon --device UDID | auto-renew on/off | auto-update on/off | switch EMAIL | login [-u EMAIL] | logout | setup | agent [--once] | run | apps ]"
        );
        return Ok(0);
    }
    let c = Config::new()?;
    if cmd == "agent" {
        return agent(&c, a.iter().any(|x| x == "--once"));
    }
    if cmd == "setup" {
        setup(&c)?;
        println!(
            "MiLoadly готов. Папка для приложений: {}",
            configured_apps_dir(&c, &c.load()?).display()
        );
        return Ok(0);
    }
    if cmd == "login" || cmd == "logout" {
        let _l = c.lock()?;
        if c.state.join("update-requested").is_file() {
            bail!("MiLoadly is updating; retry when finished")
        }
        let mut args = vec!["account".to_string(), cmd.into()];
        args.extend(a.iter().skip(1).cloned());
        let status = c.command(&c.engine, &args).status()?;
        return Ok(status.code().unwrap_or(1));
    }
    if cmd == "status" {
        let full = a.iter().any(|x| x == "--refresh");
        let f = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(c.state.join("run.lock"))?;
        let mut s = c.load()?;
        let mut watched = scan(&c)?;
        let updating = c.state.join("update-requested").is_file();
        let live =
            if !updating && f.try_lock().is_ok() && !c.state.join("update-requested").is_file() {
                s = c.load()?;
                watched = scan(&c)?;
                let live = c.devices();
                // Always retain a snapshot so the GUI remains responsive during ongoing installs.
                for d in &live {
                    let id = txt(&d["udid"]);
                    if id.is_empty() {
                        continue;
                    }
                    state_record(&mut s, id, txt(&d["name"]));
                    s["devices"][id]["last_seen"] = json!(now());
                    s["devices"][id]["last_transport"] = d["transport"].clone();
                }
                if full || !agent_running(&c) {
                    refresh_status(&c, &mut s, &watched, &live, full)
                }
                c.save(&s)?;
                live
            } else {
                // Merely show last known data; never launch a probe while updater/installer holds lock.
                Vec::new()
            };
        let v = status(&c, &s, &watched, &live);
        if a.iter().any(|x| x == "--json") {
            println!("{}", v)
        } else {
            show_status(&v)
        }
        return Ok(0);
    }
    let _l = c.lock()?;
    if c.state.join("update-requested").is_file() {
        bail!("MiLoadly is updating; retry when finished")
    }
    let mut s = c.load()?;
    match cmd {
        "mi-login" => mi::login(&c, &mut s)?,
        "mi-logout" => mi::logout(&c, &mut s)?,
        "settings" => {
            println!("{}", patch_settings(&c, &mut s, &a[1..])?);
        }
        "add" => return add(&c, &a[1..]),
        "apps" => {
            for (bid, i) in scan(&c)? {
                println!(
                    "{} {} ({}) {bid} {}",
                    txt(&i["name"]),
                    txt(&i["version"]),
                    txt(&i["build"]),
                    txt(&i["path"])
                );
            }
        }
        "limits" => {
            refresh_usage(&c, &mut s, now(), true);
            c.save(&s)?;
            let (_, selected) = c.accounts();
            let v = selected
                .map(|e| s["account_usage"][e].clone())
                .unwrap_or(V::Null);
            if a.iter().any(|x| x == "--json") {
                println!("{}", json!({"limits":v}))
            } else {
                show_limits(&v)
            }
            if v.is_null() {
                return Ok(2);
            }
        }
        "run" => println!("{}", sync(&c, &mut s, None, false)?),
        "pending" => {
            for (b, p) in entries(&s["pending"]) {
                println!("{} {} ({})", txt(&p["name"]), txt(&p["version"]), b);
            }
        }
        "switch" => {
            let email = a.get(1).context("Email required")?;
            c.switch(email)?;
            println!("Выбран Apple ID: {email}");
        }
        "auto-renew" | "auto-update" => {
            let key = cmd.replace('-', "_");
            let old = flag(&s[&key], cmd == "auto-renew");
            let new = match a.get(1).map(String::as_str).unwrap_or("toggle") {
                "on" | "вкл" => true,
                "off" | "выкл" => false,
                "toggle" => !old,
                _ => bail!("Expected on/off/toggle"),
            };
            s[&key] = json!(new);
            c.save(&s)?;
            println!(
                "{}: {}",
                cmd,
                if new {
                    "включено"
                } else {
                    "выключено"
                }
            );
        }
        "install" | "approve" => {
            let mut target = None;
            let mut names = vec![];
            let mut j = 1;
            while j < a.len() {
                if a[j] == "--device" {
                    j += 1;
                    target = Some(a.get(j).context("Missing device UDID")?.clone())
                } else {
                    names.push(a[j].clone())
                };
                j += 1
            }
            if names.is_empty() {
                bail!("Specify application")
            }
            let dev = c.devices();
            if target.is_none() {
                if dev.len() > 1 {
                    bail!("Several connected iPhones: specify --device UDID")
                }
                target = dev.first().map(|d| txt(&d["udid"]).to_string());
                if target.is_none() {
                    let known = entries(&s["devices"]);
                    if known.len() > 1 {
                        bail!("Several known iPhones are offline: specify --device UDID")
                    }
                    target = known.keys().next().cloned();
                    if target.is_none() {
                        bail!("No known iPhone; connect a device first to approve installation")
                    }
                }
            }
            if let Some(id) = &target {
                if !dev.iter().any(|d| txt(&d["udid"]) == id) && s["devices"][id].is_null() {
                    bail!("Unknown iPhone")
                }
            }
            let w = scan(&c)?;
            let mut count = 0;
            let mut bad = false;
            for name in names {
                if let Some((bid, i)) = choose(&w, &name) {
                    approve(&mut s, &bid, &i, &target, now());
                    println!("Подтверждено: {} ({bid})", txt(&i["name"]));
                    count += 1
                } else {
                    eprintln!("Не найдено приложение {name}");
                    bad = true
                }
            }
            if count == 0 {
                return Ok(2);
            }
            c.save(&s)?;
            let res = sync(&c, &mut s, target.as_deref(), false)?;
            println!("{}", res);
            if flag(&res["need_login"], false) {
                println!("Нужен вход в Apple ID")
            } else if arr(&res["devices"]).is_empty() {
                println!("Телефон сейчас не найден; установка в очереди")
            }
            if bad {
                return Ok(2);
            }
        }
        "dismiss" => {
            let name = a.get(1).context("Specify application")?;
            let (bid, i) = choose(&scan(&c)?, name).context("Application not found")?;
            pending(&mut s, &bid, &i, "отложено", now());
            s["dismissed"][&bid] = json!(decision(&i));
            remove(&mut s["approvals"], &bid);
            c.save(&s)?;
            println!("Отложено");
        }
        "renew-soon" => {
            if a.len() != 3 || a[1] != "--device" || a[2].is_empty() {
                bail!("Specify renew-soon --device UDID")
            }
            let result = sync_impl(
                &c,
                &mut s,
                Some(&a[2]),
                true,
                true,
                &mut mi::Inbox::default(),
            )?;
            if arr(&result["refreshed"]).is_empty() {
                bail!("No matching original IPA could be renewed")
            }
            println!("{}", result);
        }
        "renew" => {
            let target = a.get(1).map(|x| x.to_lowercase());
            let mut found = false;
            for (id, d) in entries(&s["devices"]) {
                for (bid, r) in entries(&d["apps"]) {
                    if !r["removed_at"].is_null() {
                        continue;
                    }
                    if target.as_ref().is_some_and(|x| {
                        !bid.to_lowercase().contains(x)
                            && !txt(&r["name"]).to_lowercase().contains(x)
                    }) {
                        continue;
                    }
                    found = true;
                    s["devices"][&id]["apps"][&bid]["next_refresh"] = json!(0);
                    s["devices"][&id]["apps"][&bid]["retry_after"] = json!(0);
                }
            }
            if !found && target.is_some() {
                bail!("Установленное приложение не найдено")
            }
            c.save(&s)?;
            println!("{}", sync(&c, &mut s, None, true)?);
        }
        _ => bail!("Unknown command: {cmd}"),
    }
    Ok(0)
}
fn main() {
    match run_cli() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("{e:#}");
            std::process::exit(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn config() -> (tempfile::TempDir, Config) {
        let home = tempfile::tempdir().unwrap();
        let p = home.path().to_path_buf();
        let c = Config {
            home: p.clone(),
            apps: p.join("Apps"),
            state: p.join("State"),
            library: p.join("Library"),
            icons: p.join("Icons"),
            tmp: p.join("Tmp"),
            log: p.join("test.log"),
            sidelight: p.join("Sidelight"),
            engine: p.join("unused-engine"),
            probe: p.join("unused-probe"),
            exe: p.join("unused-cli"),
            user: p.clone(),
        };
        for d in [&c.apps, &c.state, &c.library, &c.icons, &c.tmp] {
            fs::create_dir_all(d).unwrap();
        }
        (home, c)
    }
    #[test]
    fn preflight_does_not_invent_available_capacity() {
        let limits = json!({"is_free":true,"app_ids":{"free":0},"fetched_at":1000});
        let device = json!({"at":1000,"apps":[{},{},{}],"developer_mode":false});
        let ready = preflight(&limits, &device, true, true, true, 1001.);
        assert_eq!(ready["slots"], 0);
        assert_eq!(ready["hints"], json!(["developer", "ids"]));
        let stale = preflight(&limits, &device, true, true, true, 2101.);
        assert_eq!(stale["hints"], json!(["trust", "refresh"]));
        assert!(stale["slots"].is_null() && stale["ids"].is_null());
        let offline = preflight(&limits, &device, false, true, false, 1000.);
        assert_eq!(offline["hints"], json!(["connect", "login"]));
        let paid = preflight(
            &json!({"is_free":false,"fetched_at":1000}),
            &device,
            true,
            true,
            true,
            1000.,
        );
        assert!(paid["slots"].is_null() && paid["ids"].is_null());
    }
    #[test]
    fn upcoming_includes_expired_but_not_unknown_or_distant() {
        let t = 10. * DAY;
        for (expiry, expected) in [
            (0., false),
            (t - 1., true),
            (t + 3. * DAY, true),
            (t + 3. * DAY + 1., false),
        ] {
            assert_eq!(due_soon(&json!({"profile_expiry":expiry}), t), expected)
        }
        assert!(!due_soon(&json!({}), t));
    }
    #[test]
    fn version_order_is_numeric() {
        assert!(version_key("1.10.0") > version_key("1.9.9"));
        assert!(!newer("3 1.0", "2.0", "1"));
        assert!(matches_version("3 1.0", "1.0", "3"));
    }
    #[test]
    fn old_state_is_preserved_and_atomic() {
        let (_home, c) = config();
        fs::write(c.state.join("state.json"), r#"{"version":1,"future_field":{"do_not_lose":true},"devices":{"A":{"name":"iPhone","apps":{}}}}"#).unwrap();
        let s = c.load().unwrap();
        assert_eq!(s["future_field"]["do_not_lose"], true);
        assert!(s["auto_renew"].as_bool().unwrap());
        c.save(&s).unwrap();
        assert_eq!(read_json(&c.state.join("state.json")).unwrap(), s);
    }
    #[test]
    fn absent_app_history_retained_but_not_shown() {
        let (_home, c) = config();
        let mut s = c.load().unwrap();
        s["devices"]["phone"] = json!({"name":"Fixture","apps":{"com.example.app":{"name":"Fixture app","version":"1","build":"1","account":"fixture@example.com","signed_bundle_id":"com.example.app.TEAM123456"}}});
        // Unavailable/partial probe gives no authority to remove app.
        assert!(s["devices"]["phone"]["apps"]["com.example.app"]["removed_at"].is_null());
        let mut m = Dict::new();
        // Both bundle variants must be confirmed absent; installed() validates complete responses.
        m.insert("com.example.app".into(), V::Null);
        m.insert("com.example.app.TEAM123456".into(), V::Null);
        reconcile(&c, &mut s, "phone", &m, now());
        assert!(s["devices"]["phone"]["apps"]["com.example.app"]["removed_at"].is_number());
        let display = status(&c, &s, &Dict::new(), &[]);
        assert!(arr(&display["devices"][0]["apps"]).is_empty());
        m.insert("com.example.app.TEAM123456".into(), json!("1 1"));
        reconcile(&c, &mut s, "phone", &m, now());
        assert!(s["devices"]["phone"]["apps"]["com.example.app"]["removed_at"].is_null());
    }
    #[test]
    fn settings_patch_is_atomic_and_recomputes_due_without_install() {
        let (_home, c) = config();
        let mut s = c.load().unwrap();
        let t = now().floor();
        let anchor = t - 2. * DAY;
        let expiry = t + 10. * DAY;
        s["auto_renew"] = json!(false);
        s["devices"]["phone"] = json!({"apps":{"com.example.app":{"name":"Fixture","version":"1","build":"1","last_success_at":anchor,"profile_expiry":expiry,"next_refresh":t+DAY,"last_result":"ok","retry_after":42}}});
        c.save(&s).unwrap();
        let original = s.clone();
        assert!(
            patch_settings(
                &c,
                &mut s,
                &strs(&["--language", "ru", "--renew-hour", "99"])
            )
            .is_err()
        );
        assert_eq!(s, original);
        assert_eq!(c.load().unwrap(), original);
        let got = patch_settings(
            &c,
            &mut s,
            &strs(&[
                "--language",
                "ru",
                "--renew-mode",
                "before_1_day",
                "--renew-hour",
                "7",
            ]),
        )
        .unwrap();
        assert_eq!(got["language"], "ru");
        assert_eq!(got["renew_mode"], "before_1_day");
        assert_eq!(got["renew_hour"], 7);
        let rec = &s["devices"]["phone"]["apps"]["com.example.app"];
        assert_eq!(num(&rec["next_refresh"]), expiry - DAY);
        assert_eq!(rec["last_success_at"], anchor);
        assert_eq!(rec["retry_after"], 42);
        assert_eq!(s["auto_renew"], false);
        assert!(!c.engine.exists());
        patch_settings(&c, &mut s, &strs(&["--renew-hour", "none"])).unwrap();
        assert!(settings_json(&c, &s)["renew_hour"].is_null());
        assert_eq!(settings_json(&c, &s)["language"], "ru");
    }
    #[test]
    fn scheduling_modes_and_local_hour() {
        let t = now();
        let mut s = json!({"settings":{"renew_mode":"adaptive"}});
        assert_eq!(schedule_next(&s, t, Some(t + 7. * DAY), true), t + DAY);
        assert_eq!(
            schedule_next(&s, t, Some(t + 365. * DAY), true),
            t + 362. * DAY
        );
        s["settings"]["renew_mode"] = json!("before_3_days");
        assert_eq!(
            schedule_next(&s, t, Some(t + 7. * DAY), false),
            t + 4. * DAY
        );
        s["settings"]["renew_mode"] = json!("daily");
        s["settings"]["renew_hour"] = json!(9);
        let next = schedule_next(&s, t, Some(t + 7. * DAY), true);
        assert!(next > t && next <= t + 26. * 3600.);
        use chrono::Timelike;
        let local = chrono::DateTime::from_timestamp(next.floor() as i64, 0)
            .unwrap()
            .with_timezone(&chrono::Local);
        // No real-world timezone skips 9am in the current range.
        assert_eq!(local.hour(), 9);
    }
    #[test]
    fn selecting_folder_preserves_files_and_rejects_protected_paths() {
        let (_home, c) = config();
        let mut s = c.load().unwrap();
        let custom = c.home.join("Custom Apps");
        fs::create_dir(&custom).unwrap();
        fs::write(c.apps.join("existing.txt"), b"keep").unwrap();
        fs::write(c.library.join("original.txt"), b"keep").unwrap();
        s["approvals"]["bundle"] = json!({"key":"old"});
        s["pending"]["bundle"] = json!({"key":"old"});
        let root = c
            .home
            .ancestors()
            .last()
            .unwrap()
            .to_string_lossy()
            .to_string();
        for bad in [
            c.state.clone(),
            c.library.clone(),
            c.home.clone(),
            PathBuf::from(root),
            PathBuf::from("relative"),
        ] {
            assert!(
                patch_settings(&c, &mut s, &strs(&["--apps-dir", &bad.to_string_lossy()])).is_err()
            );
        }
        let got = patch_settings(
            &c,
            &mut s,
            &strs(&["--apps-dir", &custom.to_string_lossy()]),
        )
        .unwrap();
        let configured = PathBuf::from(txt(&got["apps_dir"]));
        assert_eq!(configured, fs::canonicalize(&custom).unwrap());
        assert_eq!(fs::read(c.apps.join("existing.txt")).unwrap(), b"keep");
        assert_eq!(fs::read(c.library.join("original.txt")).unwrap(), b"keep");
        assert!(s["approvals"].as_object().unwrap().is_empty());
        assert_eq!(
            s["folder_queue_history"][0]["approvals"]["bundle"]["key"],
            "old"
        );
        assert_eq!(configured_apps_dir(&c, &c.load().unwrap()), configured);
        // A complete IPA imported after the settings change must enter only the chosen folder.
        let ipa = c.home.join("test.ipa");
        let mut archive = zip::ZipWriter::new(File::create(&ipa).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        archive
            .start_file("Payload/Test.app/Info.plist", opts)
            .unwrap();
        archive.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.example.settings</string><key>CFBundleName</key><string>SettingsFixture</string><key>CFBundleVersion</key><string>1</string></dict></plist>"#).unwrap();
        archive.finish().unwrap();
        assert_eq!(
            add(&c, &vec![ipa.to_string_lossy().to_string()]).unwrap(),
            0
        );
        let watched = scan(&c).unwrap();
        assert!(watched.contains_key("com.example.settings"));
        assert!(Path::new(txt(&watched["com.example.settings"]["path"])).starts_with(&configured));
        patch_settings(&c, &mut s, &strs(&["--reset-apps-dir"])).unwrap();
        assert_eq!(configured_apps_dir(&c, &s), c.apps);
        assert!(scan(&c).unwrap().is_empty());
        assert_eq!(fs::read_dir(&custom).unwrap().count(), 1);
    }
}
