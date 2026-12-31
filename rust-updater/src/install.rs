//! Stage a verified update privately beside the installation, wait for the UI and background
//! agent to finish, exchange complete directories and restart. User data is never moved.
use crate::{archive, err, release, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const STAGE_PREFIX: &str = ".miloadly-update-";
#[cfg(any(not(target_os = "macos"), test))]
const MARKER: &str = ".miloadly-install";
const AGENT_LABEL: &str = "ru.mihaliks.miloadly.agent";

#[derive(Serialize, Deserialize)]
struct Plan {
    target: PathBuf,
    pid: u32,
    version: String,
}
fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}
fn backend(root: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        root.join("Contents/Resources/backend")
    } else {
        root.join("backend")
    }
}
fn gui(root: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        root.join("Contents/MacOS/MiLoadly")
    } else {
        root.join(exe("MiLoadly"))
    }
}
#[cfg(any(not(target_os = "macos"), test))]
fn portable_marker(root: &Path) -> Result<()> {
    let marker = root.join(MARKER);
    let md = fs::symlink_metadata(&marker)?;
    if !md.is_file()
        || md.file_type().is_symlink()
        || md.len() > 128
        || fs::read_to_string(marker)?.trim() != "MiLoadly"
    {
        return Err(err(
            "missing or invalid MiLoadly portable installation marker",
        ));
    }
    Ok(())
}
fn require_binary(root: &Path, file: &Path) -> Result<()> {
    let md = fs::metadata(file)?;
    if !md.is_file() || !file.canonicalize()?.starts_with(root.canonicalize()?) {
        return Err(err(format!(
            "missing or unsafe bundled executable: {}",
            file.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if md.permissions().mode() & 0o100 == 0 {
            return Err(err(format!(
                "bundled file is not executable: {}",
                file.display()
            )));
        }
    }
    Ok(())
}
#[cfg(target_os = "macos")]
fn bundle_id(root: &Path) -> Result<()> {
    let output = Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"])
        .arg(root.join("Contents/Info.plist"))
        .output()?;
    if !output.status.success()
        || String::from_utf8_lossy(&output.stdout).trim() != AGENT_LABEL.trim_end_matches(".agent")
    {
        return Err(err("not the MiLoadly macOS bundle identifier"));
    }
    Ok(())
}
#[cfg(target_os = "macos")]
fn team_id(root: &Path) -> Result<Option<String>> {
    let output = Command::new("/usr/bin/codesign")
        .args(["-dv", "--verbose=4"])
        .arg(root)
        .output()?;
    if !output.status.success() {
        return Err(err("cannot read macOS bundle signature"));
    }
    let text = String::from_utf8_lossy(&output.stderr);
    Ok(text
        .lines()
        .find_map(|s| s.strip_prefix("TeamIdentifier="))
        .filter(|v| !v.is_empty() && *v != "not set")
        .map(str::to_owned))
}
fn validate(root: &Path, verify_signature: bool) -> Result<()> {
    if !root.is_dir() || fs::symlink_metadata(root)?.file_type().is_symlink() {
        return Err(err("invalid MiLoadly installation directory"));
    }
    #[cfg(target_os = "macos")]
    {
        bundle_id(root)?;
        if verify_signature {
            let verify = Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(root)
                .output()?;
            if !verify.status.success() {
                return Err(err(format!(
                    "invalid macOS bundle signature: {}",
                    String::from_utf8_lossy(&verify.stderr)
                )));
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = verify_signature;
        portable_marker(root)?;
    }
    require_binary(root, &gui(root))?;
    let back = backend(root);
    for path in [
        back.join(exe("miloadly")),
        back.join(exe("miloadly-updater")),
        back.join("engine/bin").join(exe("sidelight-cli")),
        back.join("engine/bin").join(exe("miloadly-probe")),
    ] {
        require_binary(root, &path)?;
    }
    Ok(())
}
fn compare_team(old: &Path, new: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        if let Some(old_team) = team_id(old)? {
            if team_id(new)?.as_deref() != Some(&old_team) {
                return Err(err(
                    "update publisher TeamIdentifier differs from installed bundle",
                ));
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (old, new);
    Ok(())
}
fn safe_target(target: &Path) -> Result<PathBuf> {
    if !target.is_absolute() {
        return Err(err("update target must be absolute"));
    }
    let target = target.canonicalize()?;
    let self_path = std::env::current_exe()?.canonicalize()?;
    // Never allow an updater to swap some directory other than its own installation.
    if backend(&target)
        .join(exe("miloadly-updater"))
        .canonicalize()?
        != self_path
    {
        return Err(err("update target is not this updater's own installation"));
    }
    validate(&target, false)?;
    if cfg!(target_os = "macos") && target.extension().and_then(|s| s.to_str()) != Some("app") {
        return Err(err("macOS update target must be a .app bundle"));
    }
    Ok(target)
}
fn detach(command: &mut Command) -> &mut Command {
    command.stdin(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x00000008 | 0x00000200);
    }
    command
}

pub fn stage_and_launch(
    current: &Version,
    offered: &Version,
    target: &Path,
    pid: u32,
) -> Result<PathBuf> {
    let target = safe_target(target)?;
    let offer = release::available(current)?.ok_or_else(|| err("no eligible update available"))?;
    if release::version(&offer.version)? != *offered {
        return Err(err(
            "the available release changed; check again before confirming",
        ));
    }
    let parent = target
        .parent()
        .ok_or_else(|| err("installation has no parent directory"))?;
    let stage = tempfile::Builder::new()
        .prefix(STAGE_PREFIX)
        .tempdir_in(parent)?;
    let path = stage.path();
    let downloaded = path.join("download.asset");
    release::download(&offer, &downloaded)?;
    let new = archive::extract(&downloaded, &path.join("unpacked"), std::env::consts::OS)?;
    validate(&new, true)?;
    compare_team(&target, &new)?;
    // A copy of the running updater is placed outside the directory it will replace.
    let worker = path.join(exe("update-worker"));
    fs::copy(std::env::current_exe()?, &worker)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&worker, fs::Permissions::from_mode(0o700))?;
    }
    let plan = Plan {
        target: target.clone(),
        pid,
        version: offered.to_string(),
    };
    let mut plan_file = File::options()
        .create_new(true)
        .write(true)
        .open(path.join("plan.json"))?;
    serde_json::to_writer(&mut plan_file, &plan)?;
    plan_file.sync_all()?;
    let log_file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path.join("update.log"))?;
    let log_stderr = log_file.try_clone()?;
    let status = detach(
        Command::new(&worker)
            .arg("__apply-worker")
            .arg("--target")
            .arg(&target)
            .arg("--pid")
            .arg(pid.to_string())
            .arg("--version")
            .arg(offered.to_string()),
    )
    .stdout(log_file)
    .stderr(log_stderr)
    .current_dir(path)
    .spawn()?;
    // Do not wait: the GUI receives confirmation and exits, then the worker applies the update.
    drop(status);
    let kept = stage.keep();
    Ok(kept.join("update.log"))
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    // Signal 0 only queries process existence, never sends a signal.
    if unsafe { libc::kill(pid as libc::pid_t, 0) } == 0 {
        true
    } else {
        std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }
}
#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
    };
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return unsafe { GetLastError() } != ERROR_INVALID_PARAMETER;
    }
    let alive = unsafe { WaitForSingleObject(handle, 0) } != WAIT_OBJECT_0;
    unsafe { CloseHandle(handle) };
    alive
}
fn wait_gui(pid: u32) -> Result<()> {
    let start = Instant::now();
    while process_alive(pid) {
        if start.elapsed() > Duration::from_secs(120) {
            return Err(err("GUI is still running; update cancelled"));
        }
        thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}
fn state_dir() -> Result<PathBuf> {
    let home = std::env::var_os("MILOADLY_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|p| p.join("MiLoadly")))
        .ok_or_else(|| err("cannot locate MiLoadly state"))?;
    Ok(home.join("State"))
}
struct AgentPause {
    marker: PathBuf,
    token: String,
    lock: File,
    run_lock: File,
    was_running: bool,
}
impl AgentPause {
    fn new(stage: &Path) -> Result<Self> {
        Self::new_at(stage, &state_dir()?)
    }
    fn new_at(stage: &Path, state: &Path) -> Result<Self> {
        fs::create_dir_all(state)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(state.join("agent.lock"))?;
        let was_running = match lock.try_lock() {
            Ok(()) => {
                lock.unlock()?;
                false
            }
            Err(std::fs::TryLockError::WouldBlock) => true,
            Err(e) => return Err(e.into()),
        };
        let run_lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(state.join("run.lock"))?;
        let marker = state.join("update-requested");
        let token = stage
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| err("invalid update stage name"))?
            .to_owned();
        let mut f = File::options()
            .create_new(true)
            .write(true)
            .open(&marker)
            .map_err(|e| err(format!("another update may be active: {e}")))?;
        if let Err(e) = f.write_all(token.as_bytes()).and_then(|_| f.sync_all()) {
            let _ = fs::remove_file(&marker);
            return Err(e.into());
        }
        Ok(Self {
            marker,
            token,
            lock,
            run_lock,
            was_running,
        })
    }
    fn wait_idle(&self) -> Result<()> {
        self.wait_idle_for(Duration::from_secs(300))
    }
    fn wait_idle_for(&self, timeout: Duration) -> Result<()> {
        let start = Instant::now();
        for lock in [&self.lock, &self.run_lock] {
            loop {
                match lock.try_lock() {
                    Ok(()) => break,
                    Err(std::fs::TryLockError::WouldBlock) => (),
                    Err(e) => return Err(e.into()),
                }
                if start.elapsed() > timeout {
                    return Err(err("background agent or installation is still working; update cancelled without interrupting signing"));
                }
                thread::sleep(Duration::from_millis(500));
            }
        }
        Ok(())
    }
}
impl Drop for AgentPause {
    fn drop(&mut self) {
        // Release locks while the request still exists so waiting commands can observe it.
        let _ = self.run_lock.unlock();
        let _ = self.lock.unlock();
        if fs::read_to_string(&self.marker).ok().as_deref() == Some(&self.token) {
            let _ = fs::remove_file(&self.marker);
        }
    }
}
fn restart_agent(target: &Path) {
    #[cfg(target_os = "macos")]
    {
        let service = format!("gui/{}/{}", unsafe { libc::getuid() }, AGENT_LABEL);
        if Command::new("/bin/launchctl")
            .arg("kickstart")
            .arg(service)
            .status()
            .is_ok_and(|s| s.success())
        {
            return;
        }
    }
    let _ = detach(Command::new(backend(target).join(exe("miloadly"))).arg("agent"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .current_dir(target)
        .spawn();
}
fn restart_gui(target: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("/usr/bin/open")
            .arg("-n")
            .arg(target)
            .status()?;
        if !status.success() {
            return Err(err("could not reopen updated macOS app"));
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut process = detach(&mut Command::new(gui(target)))
            .current_dir(target)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        thread::sleep(Duration::from_secs(1));
        if let Some(status) = process.try_wait()? {
            if !status.success() {
                return Err(err("updated GUI failed immediately"));
            }
        }
    }
    Ok(())
}

// Linux and macOS can exchange complete directories atomically on filesystems supporting it.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn exchange(a: &Path, b: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(a.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "path contains NUL"))?;
    let b = CString::new(b.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "path contains NUL"))?;
    #[cfg(target_os = "macos")]
    let rc = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) };
    #[cfg(target_os = "linux")]
    let rc = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}
fn replace_installation(
    target: &Path,
    new: &Path,
    backup: &Path,
    launch: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    if backup.exists() {
        return Err(err("backup path already exists"));
    }
    // Exchange leaves the old tree in `new`, then move it to the hidden backup path.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        match exchange(target, new) {
            Ok(()) => {
                if let Err(e) = launch(target) {
                    exchange(target,new).map_err(|rollback|err(format!("update restart failed: {e}; rollback failed: {rollback}; old install at {}",new.display())))?;
                    return Err(e);
                }
                // The old tree is still safe in the private stage if this bookkeeping move fails.
                if let Err(e) = fs::rename(new, backup) {
                    eprintln!("old installation retained at {}: {e}", new.display());
                }
                return Ok(());
            }
            Err(e)
                if matches!(
                    e.raw_os_error(),
                    Some(libc::ENOSYS | libc::ENOTSUP | libc::EINVAL | libc::EXDEV)
                ) => {}
            Err(e) => return Err(e.into()),
        }
    }
    // Windows (and unsupported filesystems): all-or-nothing directory renames with restoration.
    fs::rename(target, backup)?;
    if let Err(e) = fs::rename(new, target) {
        fs::rename(backup, target).map_err(|rollback| {
            err(format!(
                "install move failed: {e}; rollback failed: {rollback}; old install at {}",
                backup.display()
            ))
        })?;
        return Err(e.into());
    }
    if let Err(e) = launch(target) {
        fs::rename(target, new).map_err(|rollback| {
            err(format!(
                "restart failed: {e}; cannot move new tree aside: {rollback}; old install at {}",
                backup.display()
            ))
        })?;
        fs::rename(backup, target).map_err(|rollback| {
            err(format!(
                "restart failed: {e}; rollback failed: {rollback}; old install at {}",
                backup.display()
            ))
        })?;
        return Err(e);
    }
    Ok(())
}

pub fn apply_staged(target: &Path, pid: u32, version: &Version) -> Result<()> {
    let me = std::env::current_exe()?.canonicalize()?;
    let stage = me
        .parent()
        .ok_or_else(|| err("missing worker staging directory"))?;
    let target = target.canonicalize()?;
    if me.file_name().and_then(|s| s.to_str()) != Some(&exe("update-worker"))
        || !stage
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with(STAGE_PREFIX))
        || stage.parent() != target.parent()
    {
        return Err(err("invalid updater staging directory"));
    }
    let plan: Plan = serde_json::from_slice(&fs::read(stage.join("plan.json"))?)?;
    if plan.target != target || plan.pid != pid || plan.version != version.to_string() {
        return Err(err("worker plan mismatch"));
    }
    let new = stage.join("unpacked").join(if cfg!(target_os = "macos") {
        "MiLoadly.app"
    } else {
        "MiLoadly"
    });
    wait_gui(pid)?;
    if let Err(e) = (|| {
        validate(&target, false)?;
        validate(&new, true)?;
        compare_team(&target, &new)
    })() {
        let _ = restart_gui(&target);
        return Err(e);
    }
    let pause = match AgentPause::new(stage) {
        Ok(p) => p,
        Err(e) => {
            let _ = restart_gui(&target);
            return Err(e);
        }
    };
    let was_running = pause.was_running;
    let result = (|| {
        pause.wait_idle()?;
        replace_installation(&target, &new, &stage.join("previous"), restart_gui)
    })();
    drop(pause);
    if was_running {
        restart_agent(&target);
    }
    if let Err(e) = result {
        let _ = restart_gui(&target);
        return Err(e);
    }
    let _ = fs::remove_file(stage.join("download.asset"));
    println!(
        "Updated to {version}. Previous installation retained in {} for recovery.",
        stage.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directory_swap_and_rollback() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("installed");
        let new = temp.path().join("new");
        let backup = temp.path().join("previous");
        fs::create_dir(&target).unwrap();
        fs::create_dir(&new).unwrap();
        fs::write(target.join("version"), "old").unwrap();
        fs::write(new.join("version"), "new").unwrap();
        assert!(replace_installation(&target, &new, &backup, |_| Err(err(
            "simulated startup failure"
        )))
        .is_err());
        assert_eq!(fs::read_to_string(target.join("version")).unwrap(), "old");
        assert_eq!(fs::read_to_string(new.join("version")).unwrap(), "new");
        replace_installation(&target, &new, &backup, |path| {
            assert_eq!(fs::read_to_string(path.join("version")).unwrap(), "new");
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read_to_string(backup.join("version")).unwrap(), "old");
    }
    #[test]
    fn agent_pause_waits_for_both_locks_and_clears_own_marker() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("State");
        fs::create_dir(&state).unwrap();
        let active = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(state.join("agent.lock"))
            .unwrap();
        active.lock().unwrap();
        let pause = AgentPause::new_at(&temp.path().join(".miloadly-update-test"), &state).unwrap();
        assert!(pause.was_running);
        assert_eq!(
            fs::read_to_string(state.join("update-requested")).unwrap(),
            ".miloadly-update-test"
        );
        active.unlock().unwrap();
        let cli = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(state.join("run.lock"))
            .unwrap();
        cli.lock().unwrap();
        assert!(pause.wait_idle_for(Duration::from_millis(1)).is_err());
        drop(pause);
        assert!(!state.join("update-requested").exists());
        cli.unlock().unwrap();
        let pause = AgentPause::new_at(&temp.path().join(".miloadly-update-next"), &state).unwrap();
        pause.wait_idle_for(Duration::from_secs(1)).unwrap();
        assert!(matches!(
            active.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        assert!(matches!(
            cli.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(pause);
        assert!(!state.join("update-requested").exists());
        active.try_lock().unwrap();
        cli.try_lock().unwrap();
    }
    #[test]
    fn marker_is_narrow() {
        let temp = tempfile::tempdir().unwrap();
        assert!(portable_marker(temp.path()).is_err());
        fs::write(temp.path().join(MARKER), "not a marker").unwrap();
        assert!(portable_marker(temp.path()).is_err());
        fs::write(temp.path().join(MARKER), "MiLoadly\n").unwrap();
        assert!(portable_marker(temp.path()).is_ok());
    }
}
