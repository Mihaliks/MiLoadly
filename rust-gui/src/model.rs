//! The public, read-only JSON contract of `miloadly status --json`.
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Status {
    pub accounts: Vec<Account>,
    pub selected_account: Option<String>,
    pub login_needed: bool,
    pub auto_renew: bool,
    pub auto_update: Option<bool>,
    pub agent_running: bool,
    pub apps_dir: String,
    pub settings: Option<Settings>,
    pub limits: Option<Limits>,
    pub apps: Vec<WatchedApp>,
    pub devices: Vec<Device>,
}

/// Configuration returned by the Rust backend. Optional in legacy status responses.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    pub renew_mode: String,
    pub renew_hour: Option<u8>,
    pub apps_dir: String,
    pub default_apps_dir: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "system".to_owned(),
            renew_mode: "adaptive".to_owned(),
            renew_hour: None,
            apps_dir: String::new(),
            default_apps_dir: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Account {
    pub email: String,
    pub team: String,
    pub selected: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Limits {
    pub email: String,
    pub team: String,
    pub team_name: String,
    pub is_free: bool,
    pub fetched_at: f64,
    pub error: Option<String>,
    pub certificates: Quota,
    pub devices: Quota,
    pub app_ids: Quota,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Quota {
    pub active: u64,
    pub limit: u64,
    pub free: u64,
    pub by_type: Vec<CertificateType>,
    pub items: Vec<QuotaItem>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct CertificateType {
    pub name: String,
    pub active: u64,
    pub limit: u64,
    pub free: u64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct QuotaItem {
    pub identifier: String,
    pub name: String,
    pub device_class: String,
    pub expires_text: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct WatchedApp {
    pub bundle_id: String,
    pub name: String,
    pub version: String,
    pub build: String,
    pub path: String,
    pub file: String,
    pub icon: Option<String>,
    pub status: String,
    pub installed: Vec<InstalledSummary>,
    pub pending: Option<Pending>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct InstalledSummary {
    pub udid: String,
    pub device: String,
    pub online: bool,
    pub version: String,
    pub build: String,
    pub days_left: Option<f64>,
    pub left_text: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Pending {
    pub status: String,
    pub reason: String,
    pub device: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preflight {
    pub trusted: bool,
    pub free: bool,
    pub slots: Option<usize>,
    pub ids: Option<usize>,
    pub hints: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Device {
    pub preflight: Option<Preflight>,
    pub udid: String,
    pub name: String,
    pub transport: String,
    pub transport_label: String,
    pub online: bool,
    pub verified: Option<bool>,
    pub last_verified_at: Option<f64>,
    pub model: Option<String>,
    pub system: Option<String>,
    pub developer_mode: Option<bool>,
    pub sideloaded_count: Option<u64>,
    pub sideloaded_limit: Option<u64>,
    pub profiles_count: Option<u64>,
    pub contents_at: Option<f64>,
    pub apps: Vec<DeviceApp>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct DeviceApp {
    pub bundle_id: String,
    pub name: String,
    pub version: String,
    pub build: String,
    pub profile_expiry: Option<f64>,
    pub expires_text: String,
    pub renew_soon: bool,
    pub days_left: Option<f64>,
    pub left_text: String,
    pub next_refresh_text: String,
    pub last_result: String,
    pub last_error: String,
    pub icon: Option<String>,
    pub managed: Option<bool>,
    pub account: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Release {
    pub version: String,
    pub tag: String,
    pub asset_name: String,
    pub bytes: u64,
    pub sha256: String,
    pub release_url: String,
    #[serde(default)]
    pub mandatory: bool,
    #[serde(default)]
    pub notes: String,
}

pub fn expiry(days: Option<f64>, ru: crate::i18n::Lang) -> String {
    let Some(days) = days.filter(|n| n.is_finite()) else {
        return "—".to_owned();
    };
    if days <= 0.0 {
        return crate::i18n::tr(ru, "Expired", "Срок истёк").into();
    }
    if days < 1.0 / 24.0 {
        format!(
            "{} {}",
            (days * 1440.0).ceil() as u64,
            crate::i18n::tr(ru, "min", "мин")
        )
    } else if days < 1.0 {
        format!(
            "{} {}",
            (days * 24.0).ceil() as u64,
            crate::i18n::tr(ru, "h", "ч")
        )
    } else {
        format!(
            "{} {}",
            days.floor() as u64,
            crate::i18n::tr(ru, "days", "дн.")
        )
    }
}

pub fn default_device(status: &Status) -> Option<String> {
    let connected = status
        .devices
        .iter()
        .filter(|d| d.online)
        .collect::<Vec<_>>();
    if connected.len() == 1 {
        Some(connected[0].udid.clone())
    } else if status.devices.len() == 1 {
        Some(status.devices[0].udid.clone())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn full() -> Status {
        serde_json::from_str(include_str!("../fixtures/full-status.json")).unwrap()
    }
    #[test]
    fn legacy_status_contract_and_optional_verified_fields() {
        let s = full();
        assert_eq!(s.limits.unwrap().app_ids.active, 10);
        assert_eq!(s.devices[0].verified, Some(true));
        assert_eq!(s.devices[1].verified, Some(false));
        let old: Status =
            serde_json::from_str(r#"{"accounts":[],"devices":[{"udid":"legacy","online":true}]}"#)
                .unwrap();
        assert_eq!(old.devices[0].verified, None);
        assert!(old.apps.is_empty());
    }
    #[test]
    fn settings_contract_and_legacy_absence() {
        let status: Status = serde_json::from_str(r#"{"settings":{"language":"ru","renew_mode":"before_1_day","renew_hour":null,"apps_dir":"/custom","default_apps_dir":"/default"}}"#).unwrap();
        let settings = status.settings.unwrap();
        assert_eq!(settings.language, "ru");
        assert_eq!(settings.renew_mode, "before_1_day");
        assert_eq!(settings.renew_hour, None);
        assert_eq!(settings.apps_dir, "/custom");
        assert!(serde_json::from_str::<Status>("{}")
            .unwrap()
            .settings
            .is_none());
    }
    #[test]
    fn target_selection_is_never_ambiguous() {
        let mut s = full();
        assert_eq!(default_device(&s).as_deref(), Some("device-1"));
        s.devices[1].online = true;
        assert_eq!(default_device(&s), None);
        s.devices[0].online = false;
        s.devices[1].online = false;
        assert_eq!(default_device(&s), None);
        s.devices.remove(0);
        assert_eq!(default_device(&s).as_deref(), Some("device-2"));
    }
    #[test]
    fn expiry_handles_unknown_expired_and_fractional_days() {
        assert_eq!(expiry(None, crate::i18n::Lang::En), "—");
        assert_eq!(expiry(Some(-1.0), crate::i18n::Lang::En), "Expired");
        assert_eq!(expiry(Some(0.5), crate::i18n::Lang::En), "12 h");
        assert_eq!(expiry(Some(2.4), crate::i18n::Lang::Ru), "2 дн.");
        assert_eq!(expiry(Some(f64::NAN), crate::i18n::Lang::En), "—");
    }
    #[test]
    fn release_offer_contract() {
        let none: Option<Release> = serde_json::from_str("null").unwrap();
        assert!(none.is_none());
        let update: Release = serde_json::from_str(r#"{"version":"0.5.1","tag":"v0.5.1","asset_name":"MiLoadly-0.5.1-windows-x64.zip","bytes":100,"sha256":"test","release_url":"https://github.com/Mihaliks/MiLoadly/releases/tag/v0.5.1"}"#).unwrap();
        assert_eq!(update.version, "0.5.1");
        assert!(!update.mandatory);
        let required: Release = serde_json::from_str(r#"{"version":"0.5.1","tag":"v0.5.1","asset_name":"MiLoadly-0.5.1-windows-x64.zip","bytes":100,"sha256":"test","release_url":"https://github.com/Mihaliks/MiLoadly/releases/tag/v0.5.1","mandatory":true}"#).unwrap();
        assert!(required.mandatory);
    }
}
