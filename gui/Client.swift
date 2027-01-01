import Foundation
import AppKit
import Combine

private let miloadlyScriptURL: URL = {
    let home = FileManager.default.homeDirectoryForCurrentUser
    if let bundled = Bundle.main.resourceURL?.appendingPathComponent("backend/miloadly"),
       FileManager.default.isExecutableFile(atPath: bundled.path) { return bundled }
    let link = home.appendingPathComponent(".local/bin/miloadly")
    if FileManager.default.fileExists(atPath: link.path) { return link }
    return Bundle.main.resourceURL!.appendingPathComponent("backend/miloadly")
}()

private let miloadlySearchPaths = [
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin"
]

@MainActor
final class MiLoadlyClient: ObservableObject {
    @Published private(set) var status: MiLoadlyStatus?
    @Published private(set) var busy = false
    @Published private(set) var miWorking = false
    @Published private(set) var miError: String?
    @Published private(set) var message: String?
    @Published var selected: Set<String> = []
    @Published var selectedDevice: String?
    @Published var autoRenew = true
    @Published var autoUpdate = false
    @Published private(set) var uiLanguage = UserDefaults.standard.string(forKey: "MiLoadlyUILanguage") ?? "system"
    var uiLocale: Locale { Locale(identifier: resolvedLanguage(uiLanguage)) }

    private var initialisedSelection = false
    private var refreshing = false
    private var generation = 0
    private let fixtureMode: Bool

    init(previewStatus: MiLoadlyStatus? = nil) {
        fixtureMode = previewStatus != nil
        if let previewStatus { applyStatus(previewStatus) }
    }

    private nonisolated static func runProcess(_ args: [String], stdin: Data? = nil) throws -> (Int32, String) {
        let fm = FileManager.default
        let tmp = fm.temporaryDirectory.appendingPathComponent("miloadly-gui-\(UUID().uuidString)")
        try fm.createDirectory(at: tmp, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: tmp) }
        let outURL = tmp.appendingPathComponent("out")
        let errURL = tmp.appendingPathComponent("err")
        fm.createFile(atPath: outURL.path, contents: Data())
        fm.createFile(atPath: errURL.path, contents: Data())
        let outHandle = try FileHandle(forWritingTo: outURL)
        let errHandle = try FileHandle(forWritingTo: errURL)
        defer {
            try? outHandle.close()
            try? errHandle.close()
        }
        let p = Process()
        p.executableURL = miloadlyScriptURL
        p.arguments = args
        var env = ProcessInfo.processInfo.environment
        env["PATH"] = miloadlySearchPaths.joined(separator: ":") + (env["PATH"].map { ":" + $0 } ?? "")
        env["PYTHONUNBUFFERED"] = "1"
        p.environment = env
        p.standardOutput = outHandle
        p.standardError = errHandle
        if let stdin {
            // Secret input (Mi ID password) goes only through the child's stdin.
            let pipe = Pipe()
            p.standardInput = pipe
            try p.run()
            defer { try? pipe.fileHandleForWriting.close() }
            try? pipe.fileHandleForWriting.write(contentsOf: stdin)
        } else {
            p.standardInput = FileHandle.nullDevice
            try p.run()
        }
        p.waitUntilExit()
        let out = (try? String(contentsOf: outURL, encoding: .utf8)) ?? ""
        let err = (try? String(contentsOf: errURL, encoding: .utf8)) ?? ""
        if p.terminationStatus == 0 && args.contains("--json") { return (0, out) }
        return (p.terminationStatus, out + err)
    }

    private func cli(_ args: [String], stdin: Data? = nil) async throws -> (Int32, String) {
        try await withCheckedThrowingContinuation { cont in
            DispatchQueue.global(qos: .userInitiated).async {
                do { cont.resume(returning: try Self.runProcess(args, stdin: stdin)) }
                catch { cont.resume(throwing: error) }
            }
        }
    }

    private func summarizeFailure(_ output: String, code: Int32) -> String {
        let text = output.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.contains("Нужен вход") || text.contains("войти") { return "Нужен вход в Apple ID" }
        if text.contains("не найден") && (text.contains("Телефон") || text.contains("телефон")) { return "Телефон не на связи" }
        if text.contains("Пока не установлено") { return "Телефон не откликнулся" }
        if let line = text.split(separator: "\n").map(String.init).last(where: { !$0.trimmingCharacters(in: .whitespaces).isEmpty }) {
            let clean = line.trimmingCharacters(in: .whitespacesAndNewlines)
            return String(clean.prefix(160))
        }
        return "Не удалось выполнить действие"
    }

    private func applyStatus(_ decoded: MiLoadlyStatus) {
        if status != decoded { status = decoded }
        if let lang = decoded.settings?.language, miLoadlyLanguages.contains(lang), lang != uiLanguage {
            uiLanguage = lang
            if !fixtureMode { UserDefaults.standard.set(lang, forKey: "MiLoadlyUILanguage") }
        }
        if autoRenew != decoded.auto_renew { autoRenew = decoded.auto_renew }
        if autoUpdate != (decoded.auto_update ?? false) { autoUpdate = decoded.auto_update ?? false }
        let devices = Set(decoded.devices.map(\.udid))
        if let selectedDevice, !devices.contains(selectedDevice) { self.selectedDevice = nil }
        if self.selectedDevice == nil {
            let online = decoded.devices.filter(\.online)
            if online.count == 1 { self.selectedDevice = online[0].udid }
            else if decoded.devices.count == 1 { self.selectedDevice = decoded.devices[0].udid }
        }
        let ids = Set(decoded.apps.map(\.bundle_id))
        if !initialisedSelection {
            selected = Set(decoded.apps.filter { $0.status == "ready" || $0.status == "update" }.map(\.bundle_id))
            initialisedSelection = true
        } else {
            let next = selected.intersection(ids)
            if next != selected { selected = next }
        }
        if message == "MiLoadly недоступен" { message = nil }
        if let mi = decoded.mi_id, mi.signedIn, (mi.error ?? "").isEmpty { miError = nil }
    }

    func refresh() {
        guard !fixtureMode && !busy && !refreshing else { return }
        refreshing = true
        let requestedGeneration = generation
        Task { [weak self] in
            guard let self else { return }
            defer { self.refreshing = false }
            guard let decoded = await self.fetchStatus(), self.generation == requestedGeneration, !self.busy else { return }
            self.applyStatus(decoded)
        }
    }

    private func fetchStatus(refreshLimits: Bool = false) async -> MiLoadlyStatus? {
        var args = ["status", "--json"]
        if refreshLimits { args.append("--refresh") }
        do {
            let (code, out) = try await cli(args)
            guard code == 0, let data = out.data(using: .utf8) else { return nil }
            return try JSONDecoder().decode(MiLoadlyStatus.self, from: data)
        } catch { return nil }
    }

    func load(refreshLimits: Bool = false) {
        guard !fixtureMode && !busy else { return }
        busy = true
        generation += 1
        Task { [weak self] in
            guard let self else { return }
            defer { self.busy = false }
            if let decoded = await self.fetchStatus(refreshLimits: refreshLimits) { self.applyStatus(decoded) }
            else { self.message = "MiLoadly недоступен" }
        }
    }

    private func perform(_ args: [String], successMessage: String? = nil) {
        guard !busy else { return }
        busy = true
        generation += 1
        message = nil
        Task { [weak self] in
            guard let self else { return }
            do {
                let (code, out) = try await self.cli(args)
                if code != 0 {
                    self.message = self.summarizeFailure(out, code: code)
                } else if out.contains("Нужен вход") {
                    self.message = "Нужен вход в Apple ID"
                } else if out.contains("Пока не установлено") {
                    self.message = "Телефон не откликнулся"
                } else if out.contains("Телефон сейчас не найден") && !args.contains("auto-renew") {
                    self.message = "Телефон не на связи"
                } else {
                    self.message = successMessage
                }
            } catch {
                self.message = "Не удалось выполнить действие"
            }
            await self.reloadStatus()
            self.busy = false
        }
    }

    private func reloadStatus() async {
        if let decoded = await fetchStatus() { applyStatus(decoded) }
        else { message = "MiLoadly недоступен" }
    }

    func switchAccount(_ email: String) {
        guard status?.selected_account != email else { return }
        perform(["switch", email])
    }

    private func summarizeMiIDFailure(_ output: String) -> String {
        let text = output.trimmingCharacters(in: .whitespacesAndNewlines)
        if let line = text.split(separator: "\n").map(String.init).first(where: { !$0.trimmingCharacters(in: .whitespaces).isEmpty }) {
            return String(line.trimmingCharacters(in: .whitespacesAndNewlines).prefix(160))
        }
        return tr("Не удалось войти в Mi ID")
    }

    func miLogin(login: String, password: String) {
        guard !busy else { return }
        let name = login.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, !password.isEmpty else { return }
        var body = (try? JSONSerialization.data(withJSONObject: ["login": name, "password": password], options: [])) ?? Data()
        body.append(0x0A)
        busy = true
        miWorking = true
        miError = nil
        message = nil
        generation += 1
        Task { [weak self] in
            guard let self else { return }
            defer {
                self.miWorking = false
                self.busy = false
            }
            do {
                let (code, out) = try await self.cli(["mi-login"], stdin: body)
                if code != 0 { self.miError = self.summarizeMiIDFailure(out) }
            } catch {
                self.miError = tr("Не удалось войти в Mi ID")
            }
            await self.reloadStatus()
        }
    }

    func miLogout() {
        guard !busy else { return }
        busy = true
        miWorking = true
        miError = nil
        message = nil
        generation += 1
        Task { [weak self] in
            guard let self else { return }
            defer {
                self.miWorking = false
                self.busy = false
            }
            do {
                let (code, out) = try await self.cli(["mi-logout"])
                if code != 0 { self.miError = self.summarizeMiIDFailure(out) }
            } catch {
                self.miError = tr("Не удалось выйти из Mi ID")
            }
            await self.reloadStatus()
        }
    }

    func setAutoRenew(_ on: Bool) {
        guard !busy else { return }
        autoRenew = on
        perform(["auto-renew", on ? "on" : "off"])
    }

    func setAutoUpdate(_ on: Bool) {
        guard !busy else { return }
        autoUpdate = on
        perform(["auto-update", on ? "on" : "off"])
    }

    func installSelected() {
        guard !selected.isEmpty else { return }
        let ordered = (status?.apps.map(\.bundle_id) ?? []).filter { selected.contains($0) }
        let ids = ordered.isEmpty ? Array(selected).sorted() : ordered
        let target = selectedDevice.map { ["--device", $0] } ?? []
        perform(["install"] + target + ids)
    }

    func renewSoon(_ device: MiLoadlyDevice) {
        guard device.online, device.verified == true, !device.udid.isEmpty else { return }
        perform(["renew-soon", "--device", device.udid])
    }

    func renewNow() {
        perform(["renew"])
    }

    func dismiss(_ bundleID: String) {
        selected.remove(bundleID)
        perform(["dismiss", bundleID])
    }

    func addIPAs(_ paths: [String]) {
        guard !paths.isEmpty else { return }
        perform(["add"] + paths)
    }

    func saveSettings(language: String, mode: String, hour: Int?, appsDir: String?, resetFolder: Bool) {
        var args = ["settings", "--language", language, "--renew-mode", mode, "--renew-hour", hour.map(String.init) ?? "none", "--json"]
        if resetFolder { args.append("--reset-apps-dir") }
        else if let appsDir { args += ["--apps-dir", appsDir] }
        perform(args)
    }

    func enableAgent() { perform(["setup"], successMessage: nil) }

    func revealQueue() {
        let path = status?.apps_dir ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("MiLoadly/Apps").path
        NSWorkspace.shared.open(URL(fileURLWithPath: path, isDirectory: true))
    }

    func openLoginInTerminal() {
        let script = miloadlyScriptURL.path
        let cmd = "'\(script.replacingOccurrences(of: "'", with: "'\\''"))' login"
        let escaped = cmd.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
        let apple = "tell application \"Terminal\"\ndo script \"\(escaped)\"\nactivate\nend tell"
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
        p.arguments = ["-e", apple]
        try? p.run()
    }
}
