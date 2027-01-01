import Foundation

struct MiLoadlyAccount: Codable, Identifiable, Equatable {
    let email: String
    let team: String
    let selected: Bool
    var id: String { email }
}

struct MiLoadlyInstalledSummary: Codable, Identifiable, Equatable {
    let udid: String
    let device: String
    let online: Bool
    let version: String
    let build: String
    let days_left: Double?
    let left_text: String
    var id: String { udid + "|" + version + "|" + build }
}

struct MiLoadlyPending: Codable, Equatable {
    let bundle_id: String
    let name: String
    let version: String
    let build: String
    let status: String
    let reason: String
    let device: String?
}

struct MiLoadlyWatchedApp: Codable, Identifiable, Equatable {
    let bundle_id: String
    let name: String
    let version: String
    let build: String
    let path: String
    let file: String
    let icon: String?
    let status: String
    let installed: [MiLoadlyInstalledSummary]
    let pending: MiLoadlyPending?
    var id: String { bundle_id }
}

struct MiLoadlyDeviceApp: Codable, Identifiable, Equatable {
    let bundle_id: String
    let name: String
    let version: String
    let build: String
    let profile_expiry: Double?
    let expires_text: String?
    let renew_soon: Bool?
    let days_left: Double?
    let left_text: String
    let next_refresh_text: String
    let last_result: String
    let last_error: String
    let icon: String?
    let managed: Bool?
    let account: String?
    var id: String { bundle_id }
}

struct MiLoadlyPreflight: Codable, Equatable {
    let trusted: Bool
    let free: Bool
    let slots: Int?
    let ids: Int?
    let hints: [String]
}

struct MiLoadlyDevice: Codable, Identifiable, Equatable {
    let preflight: MiLoadlyPreflight?
    let udid: String
    let name: String
    let transport: String
    let transport_label: String
    let online: Bool
    let verified: Bool?
    let last_verified_at: Double?
    let model: String?
    let system: String?
    let developer_mode: Bool?
    let sideloaded_count: Int?
    let sideloaded_limit: Int?
    let profiles_count: Int?
    let contents_at: Double?
    let apps: [MiLoadlyDeviceApp]
    var id: String { udid }
}

struct MiLoadlyCertType: Codable, Identifiable, Equatable {
    let name: String
    let active: Int
    let limit: Int
    let free: Int
    var id: String { name }
}

struct MiLoadlyCertificates: Codable, Equatable {
    let active: Int
    let limit: Int
    let free: Int
    let by_type: [MiLoadlyCertType]
}

struct MiLoadlyLimitDevice: Codable, Identifiable, Equatable {
    let name: String
    let device_class: String
    let udid: String
    let expires: Double?
    let days_left: Double?
    let expires_text: String
    var id: String { udid.isEmpty ? name + "|" + expires_text : udid }
}

struct MiLoadlyDeviceLimits: Codable, Equatable {
    let active: Int
    let limit: Int
    let free: Int
    let items: [MiLoadlyLimitDevice]
}

struct MiLoadlyAppIDItem: Codable, Identifiable, Equatable {
    let identifier: String
    let name: String
    var id: String { identifier }
}

struct MiLoadlyAppIDLimits: Codable, Equatable {
    let active: Int
    let limit: Int
    let free: Int
    let items: [MiLoadlyAppIDItem]
}

struct MiLoadlyLimits: Codable, Equatable {
    let email: String
    let team: String
    let team_name: String
    let is_free: Bool
    let fetched_at: Double
    let error: String?
    let certificates: MiLoadlyCertificates
    let devices: MiLoadlyDeviceLimits
    let app_ids: MiLoadlyAppIDLimits
}

struct MiLoadlySettings: Codable, Equatable {
    let language: String
    let renew_mode: String
    let renew_hour: Int?
    let apps_dir: String
    let default_apps_dir: String
}

struct MiLoadlyMiID: Codable, Equatable {
    let login: String?
    let error: String?
    let targets: [String: String]?

    var signedIn: Bool {
        !(login ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    func target(for udid: String) -> String? {
        guard signedIn, let code = targets?[udid], miLoadlyValidTargetCode(code) else { return nil }
        return code
    }
}

func miLoadlyValidTargetCode(_ code: String) -> Bool {
    guard code.count == 10, !code.isEmpty else { return false }
    return code.unicodeScalars.allSatisfy { scalar in
        (scalar.value >= 48 && scalar.value <= 57) || (scalar.value >= 65 && scalar.value <= 70) || (scalar.value >= 97 && scalar.value <= 102)
    }
}

struct MiLoadlyStatus: Codable, Equatable {
    let accounts: [MiLoadlyAccount]
    let selected_account: String?
    let login_needed: Bool
    let auto_renew: Bool
    let auto_update: Bool?
    let agent_running: Bool
    let gui_app_installed: Bool?
    let apps_dir: String
    let settings: MiLoadlySettings?
    let limits: MiLoadlyLimits?
    let apps: [MiLoadlyWatchedApp]
    let devices: [MiLoadlyDevice]
    let mi_id: MiLoadlyMiID?
}
