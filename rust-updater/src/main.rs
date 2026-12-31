//! The updater accepts releases only from the fixed MiLoadly GitHub repository.
//! A user explicitly confirms a particular version before the GUI invokes `apply`.
mod archive;
mod install;
mod release;

use serde_json::json;
use std::{collections::BTreeMap, ffi::OsString, path::PathBuf};

pub(crate) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
fn err(s: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    s.into().into()
}

fn parse_flags(
    args: impl IntoIterator<Item = OsString>,
    required: &[&str],
) -> Result<BTreeMap<String, OsString>> {
    let mut args = args.into_iter();
    let mut result = BTreeMap::new();
    while let Some(k) = args.next() {
        let k = k.to_str().ok_or_else(|| err("flag is not UTF-8"))?;
        if !required.contains(&k) || result.contains_key(k) {
            return Err(err(format!("unexpected or duplicate flag: {k}")));
        }
        let value = args
            .next()
            .ok_or_else(|| err(format!("missing value for {k}")))?;
        result.insert(k.to_owned(), value);
    }
    if let Some(k) = required.iter().find(|k| !result.contains_key(**k)) {
        return Err(err(format!("missing {k}")));
    }
    Ok(result)
}
fn flag_text<'a>(f: &'a BTreeMap<String, OsString>, key: &str) -> Result<&'a str> {
    f[key].to_str().ok_or_else(|| err(format!("invalid {key}")))
}
fn pid(f: &BTreeMap<String, OsString>) -> Result<u32> {
    let pid: u32 = flag_text(f, "--pid")?.parse()?;
    if pid < 2 || pid > i32::MAX as u32 || pid == std::process::id() {
        return Err(err("invalid GUI PID"));
    }
    Ok(pid)
}
fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let command = args.next().ok_or_else(|| err("Usage: miloadly-updater check --current VERSION | apply --current VERSION --version OFFERED --target PATH --pid PID"))?;
    match command.to_str() {
        Some("check") => {
            let f = parse_flags(args, &["--current"])?;
            let current = release::version(flag_text(&f, "--current")?)?;
            // No connection or no eligible published release is a normal startup condition.
            let available = release::available(&current).ok().flatten();
            println!("{}", serde_json::to_string(&available)?);
        }
        Some("apply") => {
            let f = parse_flags(args, &["--current", "--version", "--target", "--pid"])?;
            let current = release::version(flag_text(&f, "--current")?)?;
            let offered = release::version(flag_text(&f, "--version")?)?;
            let target = PathBuf::from(&f["--target"]);
            let pid = pid(&f)?;
            let log_path = install::stage_and_launch(&current, &offered, &target, pid)?;
            println!(
                "{}",
                json!({"started":true,"version":offered.to_string(),"log_path": log_path})
            );
        }
        Some("__apply-worker") => {
            let f = parse_flags(args, &["--target", "--pid", "--version"])?;
            let target = PathBuf::from(&f["--target"]);
            let pid = pid(&f)?;
            let version = release::version(flag_text(&f, "--version")?)?;
            install::apply_staged(&target, pid, &version)?;
        }
        _ => return Err(err("unknown updater command")),
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("MiLoadly updater: {e}");
        std::process::exit(1);
    }
}
