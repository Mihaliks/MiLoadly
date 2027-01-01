//! Subprocess boundaries keep all device, signing and networking work off the UI thread.
use crate::model::{Release, Status};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug)]
pub struct Runtime {
    pub cli: PathBuf,
    pub updater: PathBuf,
    pub install_dir: PathBuf,
}

fn binary_name(stem: &str) -> OsString {
    if cfg!(target_os = "windows") {
        format!("{stem}.exe").into()
    } else {
        stem.into()
    }
}

impl Runtime {
    pub fn discover() -> Self {
        let current = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("MiLoadly"));
        let install_dir = current
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let cli = std::env::var_os("MILOADLY_CLI")
            .map(PathBuf::from)
            .unwrap_or_else(|| install_dir.join("backend").join(binary_name("miloadly")));
        let updater = install_dir
            .join("backend")
            .join(binary_name("miloadly-updater"));
        Self {
            cli,
            updater,
            install_dir,
        }
    }

    pub fn can_update(&self) -> bool {
        self.updater.is_file() && self.install_dir.join(".miloadly-install").is_file()
    }

    pub fn command(&self, args: &[OsString]) -> Result<String, String> {
        output(&self.cli, args).and_then(check_output)
    }

    pub fn status(&self, refresh: bool) -> Result<Status, String> {
        let mut args = words(&["status", "--json"]);
        if refresh {
            args.push("--refresh".into());
        }
        let text = self.command(&args)?;
        serde_json::from_str(&text).map_err(|e| format!("Invalid backend status: {e}"))
    }

    /// Sends the Mi ID credentials only through stdin as JSON, never argv/env/logs.
    pub fn mi_login(&self, login: &str, password: &str) -> Result<(), String> {
        #[derive(serde::Serialize)]
        struct Credentials<'a> {
            login: &'a str,
            password: &'a str,
        }
        let mut input = serde_json::to_vec(&Credentials { login, password })
            .map_err(|_| "Could not encode Mi ID login".to_owned())?;
        input.push(b'\n');
        let result = output_with_stdin(&self.cli, &words(&["mi-login"]), &input)
            .and_then(check_output)
            .map_err(short_error)?;
        let _ = result;
        Ok(())
    }

    pub fn mi_logout(&self) -> Result<(), String> {
        self.command(&words(&["mi-logout"]))
            .map(|_| ())
            .map_err(short_error)
    }

    pub fn check_update(&self) -> Result<Option<Release>, String> {
        if !self.can_update() {
            return Ok(None);
        }
        let text = output(&self.updater, &words(&["check", "--current", VERSION]))
            .and_then(check_output)?;
        serde_json::from_str(&text).map_err(|e| format!("Invalid update response: {e}"))
    }

    pub fn apply_update(&self, release: &Release) -> Result<(), String> {
        if !self.can_update() {
            return Err("This app is not an updateable release bundle".into());
        }
        let mut args = words(&[
            "apply",
            "--current",
            VERSION,
            "--version",
            &release.version,
            "--target",
        ]);
        args.push(self.install_dir.as_os_str().into());
        args.extend(words(&["--pid", &std::process::id().to_string()]));
        let text = output(&self.updater, &args).and_then(check_output)?;
        #[derive(serde::Deserialize)]
        struct Started {
            started: bool,
            version: String,
        }
        let answer: Started =
            serde_json::from_str(&text).map_err(|_| "Invalid update handoff".to_owned())?;
        if !answer.started || answer.version != release.version {
            return Err("The requested update was not staged".into());
        }
        Ok(())
    }
}

pub fn words(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

fn output(program: &Path, args: &[OsString]) -> Result<Output, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output().map_err(|e| {
        format!(
            "Could not run {}: {e}",
            program.file_name().unwrap_or_default().to_string_lossy()
        )
    })
}

fn output_with_stdin(program: &Path, args: &[OsString], input: &[u8]) -> Result<Output, String> {
    use std::io::Write;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| {
        format!(
            "Could not run {}: {e}",
            program.file_name().unwrap_or_default().to_string_lossy()
        )
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input);
    }
    let result = child.wait_with_output().map_err(|e| {
        format!(
            "Could not run {}: {e}",
            program.file_name().unwrap_or_default().to_string_lossy()
        )
    })?;
    Ok(result)
}

fn short_error(message: String) -> String {
    let line = message
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("Mi ID request failed");
    line.chars().take(180).collect()
}

fn check_output(result: Output) -> Result<String, String> {
    let text = String::from_utf8_lossy(&result.stdout);
    if result.status.success() {
        return Ok(text.trim().to_owned());
    }
    let err = String::from_utf8_lossy(&result.stderr);
    let message = if err.trim().is_empty() {
        text.trim()
    } else {
        err.trim()
    };
    let cleaned: String = message
        .chars()
        .rev()
        .take(2000)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Err(if cleaned.is_empty() {
        format!("Command exited with {}", result.status)
    } else {
        cleaned
    })
}

/// The signing helper owns credential entry (including hidden password and 2FA).
/// No password, OTP, shell interpolation or captured terminal output enters the GUI.
pub fn launch_login(runtime: &Runtime) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        Command::new(&runtime.cli)
            .arg("login")
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(target_os = "linux")]
    {
        let variants: &[(&str, &[&str])] = &[
            ("x-terminal-emulator", &["-e"]),
            ("gnome-terminal", &["--"]),
            ("konsole", &["-e"]),
            ("xfce4-terminal", &["-x"]),
            ("kitty", &[]),
            ("alacritty", &["-e"]),
            ("xterm", &["-e"]),
        ];
        for (program, flags) in variants {
            match Command::new(program)
                .args(*flags)
                .arg(&runtime.cli)
                .arg("login")
                .spawn()
            {
                Ok(_) => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("Could not open terminal: {e}")),
            }
        }
        Err(format!(
            "Open your terminal and run: {} login",
            runtime.cli.display()
        ))
    }
    #[cfg(target_os = "macos")]
    {
        // AppleScript quoting and shell quoting are independent. Treat the path as data.
        let shell = format!(
            "'{}' login",
            runtime.cli.to_string_lossy().replace('\'', "'\\''")
        );
        let apple = format!(
            "tell application \"Terminal\"\n do script \"{}\"\n activate\nend tell",
            shell.replace('\\', "\\\\").replace('"', "\\\"")
        );
        Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(apple)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        Err("Open your terminal and run miloadly login".into())
    }
}

pub fn reveal_folder(path: &Path) -> Result<(), String> {
    if !path.is_dir() {
        return Err("App queue directory is not available".into());
    }
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Command::new(program)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn ipa_paths(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    paths
        .into_iter()
        .filter(|p| {
            p.extension()
                .and_then(OsStr::to_str)
                .is_some_and(|x| x.eq_ignore_ascii_case("ipa"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ipa_filter_preserves_multi_file_paths_and_case() {
        let paths = ipa_paths([
            PathBuf::from("My app.ipa"),
            PathBuf::from("another.IPA"),
            PathBuf::from("notes.txt"),
        ]);
        assert_eq!(
            paths,
            [PathBuf::from("My app.ipa"), PathBuf::from("another.IPA")]
        );
    }
    #[test]
    fn backend_path_is_separate_from_window_executable() {
        let runtime = Runtime::discover();
        if std::env::var_os("MILOADLY_CLI").is_none() {
            assert_eq!(
                runtime.cli,
                runtime
                    .install_dir
                    .join("backend")
                    .join(binary_name("miloadly"))
            );
        }
        assert_eq!(
            runtime.updater,
            runtime
                .install_dir
                .join("backend")
                .join(binary_name("miloadly-updater"))
        );
    }
}
