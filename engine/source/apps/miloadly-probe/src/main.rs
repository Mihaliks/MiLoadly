//! Small MiLoadly helper on top of Sidelight's open-source device library:
//! lists phones in reach (cable or Wi-Fi), reports installed versions of given bundle IDs,
//! reads sideloaded apps with icons and reports account limits.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use sidelight_core::developer::DeveloperSession;
use sidelight_core::AnisetteConfiguration;
use sidelight_store::AccountStore;
use sidelight_utils::{Device, get_device_for_id, left_out, usbmuxd};
use serde_json::{Value, json};

fn unix(t: SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn option_unix(t: Option<SystemTime>) -> Value {
    match t {
        Some(t) => json!(unix(t)),
        None => Value::Null,
    }
}

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("devices") => {
            let mut conn = usbmuxd().connect(0).await?;
            let raw = conn.get_devices().await?;
            let mut by_udid: BTreeMap<String, serde_json::Value> = BTreeMap::new();
            for d in raw.into_iter().filter(|d| !left_out(d)) {
                let dev = match tokio::time::timeout(Duration::from_secs(5), Device::new(d)).await {
                    Ok(dev) => dev,
                    Err(_) => continue,
                };
                let transport = match dev.usbmuxd_device.as_ref().map(|x| &x.connection_type) {
                    Some(idevice::usbmuxd::Connection::Usb) => "usb".to_string(),
                    Some(idevice::usbmuxd::Connection::Network(ip)) => format!("wifi:{ip}"),
                    _ => "other".to_string(),
                };
                let entry = serde_json::json!({"udid": dev.udid, "name": dev.shown_name(), "transport": transport});
                match by_udid.get(&dev.udid) {
                    Some(old) if old.get("transport").and_then(|v| v.as_str()) == Some("usb") => {}
                    _ => { by_udid.insert(dev.udid.clone(), entry); }
                }
            }
            println!("{}", serde_json::to_string(&by_udid.into_values().collect::<Vec<_>>())?);
        }
        Some("installed") => {
            let mut udid = String::new();
            let mut bundles: Vec<String> = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--udid" if i + 1 < args.len() => { udid = args[i + 1].clone(); i += 2; }
                    "--bundle" if i + 1 < args.len() => { bundles.push(args[i + 1].clone()); i += 2; }
                    _ => { i += 1; }
                }
            }
            if udid.is_empty() {
                return Err("missing --udid".into());
            }
            let device = get_device_for_id(&udid).await?;
            let mut apps: BTreeMap<String, Option<String>> = BTreeMap::new();
            let mut errors: Vec<String> = Vec::new();
            for b in bundles {
                match tokio::time::timeout(Duration::from_secs(12), device.installed_version(&b)).await {
                    Ok(Ok(v)) => { apps.insert(b, v); }
                    Ok(Err(e)) => { errors.push(format!("{b}: {e}")); apps.insert(b, None); }
                    Err(_) => { errors.push(format!("{b}: timed out")); apps.insert(b, None); }
                }
            }
            println!("{}", serde_json::to_string(&serde_json::json!({
                "udid": udid, "apps": apps, "errors": errors
            }))?);
        }
        Some("contents") => {
            let mut udid = String::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--udid" if i + 1 < args.len() => { udid = args[i + 1].clone(); i += 2; }
                    _ => { i += 1; }
                }
            }
            if udid.is_empty() {
                return Err("missing --udid".into());
            }
            let device = get_device_for_id(&udid).await?;
            let contents = match tokio::time::timeout(Duration::from_secs(45), device.contents()).await {
                Ok(Ok(c)) => c,
                Ok(Err(e)) => return Err(e.into()),
                Err(_) => return Err("contents timed out".into()),
            };
            let apps: Vec<Value> = contents.apps.iter().map(|app| {
                let expiry = sidelight_utils::contents::runs_out(&contents.profiles, &app.bundle_id);
                json!({
                    "bundle_id": app.bundle_id,
                    "name": app.name,
                    "version": app.version,
                    "profile_expiry": option_unix(expiry),
                    "icon_base64": app.icon.as_ref().map(|data| {
                        base64::engine::general_purpose::STANDARD.encode(data)
                    }),
                })
            }).collect();
            let profiles: Vec<Value> = contents.profiles.iter().map(|p| json!({
                "app_id": p.app_id,
                "team": p.team,
                "name": p.name,
                "expires": unix(p.expires),
            })).collect();
            println!("{}", serde_json::to_string(&json!({
                "udid": udid,
                "model": contents.model,
                "system": contents.system,
                "developer_mode": contents.developer_mode,
                "apps": apps,
                "profiles": profiles,
            }))?);
        }
        Some("account") => {
            let mut config_dir = String::new();
            let mut email = String::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--config-dir" if i + 1 < args.len() => { config_dir = args[i + 1].clone(); i += 2; }
                    "--email" if i + 1 < args.len() => { email = args[i + 1].clone(); i += 2; }
                    _ => { i += 1; }
                }
            }
            let dir = if config_dir.is_empty() {
                let home = std::env::var("HOME")?;
                PathBuf::from(home).join(".config/Sidelight")
            } else {
                PathBuf::from(config_dir)
            };
            let store = AccountStore::load(&Some(dir.join("accounts.json"))).await?;
            let email = if email.is_empty() {
                store.selected_account().map(|a| a.email().clone()).ok_or("no selected account")?
            } else {
                email
            };
            let (account, route) = store.sign_in(&email)?.ok_or("account not found")?;
            let config = AnisetteConfiguration::default().set_configuration_path(dir);
            let session = DeveloperSession::new(
                account.adsid().clone(),
                account.xcode_gs_token().clone(),
                config,
                route.clone(),
            ).await?;
            let teams = session.qh_list_teams().await?.teams;
            let saved_team = account.team_id().clone();
            let team = teams.iter()
                .find(|t| t.team_id == saved_team)
                .or_else(|| teams.first())
                .ok_or("no team")?;
            let team_id = team.team_id.clone();
            let is_free = team.xcode_free_only || team.current_team_member.roles.as_ref().is_some_and(|roles| {
                roles.iter().any(|r| r.to_ascii_uppercase().contains("FREE"))
            });
            let certs = session.qh_list_certs(&team_id).await?.certificates;
            let devices = session.qh_list_devices(&team_id).await?.devices;
            let app_ids = session.v1_list_app_ids(&team_id, None).await?.data;
            let certs_json: Vec<Value> = certs.iter().map(|c| {
                let exp: SystemTime = c.expiration_date.into();
                let kind = c.cert_type.as_ref().map(|t| t.name.clone()).unwrap_or_else(|| {
                    let low = c.name.to_ascii_lowercase();
                    if low.contains("apple development") {
                        "Apple Development".to_string()
                    } else if low.contains("ios development") {
                        "iOS Development".to_string()
                    } else {
                        "Development".to_string()
                    }
                });
                let max_active = c.cert_type.as_ref()
                    .and_then(|t| t.max_active.as_unsigned())
                    .unwrap_or(2);
                json!({
                    "name": c.name,
                    "machine_name": c.machine_name,
                    "expires": unix(exp),
                    "type": {"name": kind, "max_active": max_active},
                })
            }).collect();
            let devices_json: Vec<Value> = devices.iter().map(|d| {
                let exp = d.expiration_date.map(|e| -> SystemTime { e.into() });
                json!({
                    "name": d.name,
                    "device_class": d.device_class,
                    "platform": d.device_platform,
                    "udid": d.device_number,
                    "expires": option_unix(exp),
                })
            }).collect();
            let app_ids_json: Vec<Value> = app_ids.iter().map(|a| json!({
                "identifier": a.attributes.identifier,
                "name": a.attributes.name,
            })).collect();
            println!("{}", serde_json::to_string(&json!({
                "email": email,
                "team": team_id,
                "team_name": team.name,
                "is_free": is_free,
                "certificates": certs_json,
                "devices": devices_json,
                "app_ids": app_ids_json,
                "fetched_at": unix(SystemTime::now()),
            }))?);
        }
        Some(other) => return Err(format!("unknown command: {other}").into()),
    }
    Ok(())
}
