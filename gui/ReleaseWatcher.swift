import SwiftUI
import Foundation
import AppKit

private struct ReleaseInfo: Decodable, Identifiable {
    let version: String
    let tag: String
    let asset_name: String
    let bytes: UInt64
    let sha256: String
    let release_url: String
    let mandatory: Bool?
    let notes: String?
    var summary: String {
        let current = Bundle.main.object(forInfoDictionaryKey: "MiLoadlyReleaseVersion") as? String ?? "—"
        let size = ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .file)
        let details = notes.flatMap { $0.isEmpty ? nil : $0 } ??
            String.localizedStringWithFormat(tr("Версия %@ будет загружена из официального релиза GitHub."), version)
        return "\(current) → \(version) · \(size)\n\n" + details
    }
    var required: Bool { mandatory ?? false }
    var id: String { version }
}

@MainActor final class ReleaseWatcher: ObservableObject {
    @Published fileprivate var offer: ReleaseInfo?
    @Published fileprivate var failure = false
    @Published fileprivate var downloading = false
    @Published fileprivate var prompt: ReleaseInfo?
    @Published var checking = false
    @Published var feedback: String?
    var available: Bool { offer != nil }
    var version: String? { offer?.version }
    var working: Bool { checking || downloading }
    func showOffer() {
        if let offer { prompt = offer } else { check(manual: true) }
    }
    private var lastCheck = Date.distantPast
    private var attempted: String?
    private let current = Bundle.main.object(forInfoDictionaryKey: "MiLoadlyReleaseVersion") as? String ?? "0.5.0-beta.8"
    private var helper: URL? { Bundle.main.resourceURL?.appendingPathComponent("backend/miloadly-updater") }

    private nonisolated static func run(helper: URL, args: [String]) throws -> Data {
        let process = Process()
        let output = Pipe()
        process.executableURL = helper
        process.arguments = args
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        try process.run()
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else { throw CocoaError(.fileReadUnknown) }
        return data
    }
    func check(manual: Bool = false) {
        guard !working, manual || Date().timeIntervalSince(lastCheck) >= 900,
              let helper, FileManager.default.isExecutableFile(atPath: helper.path) else { return }
        lastCheck = Date()
        checking = true
        feedback = nil
        let current = current
        Task { [weak self] in
            let result = await Task.detached(priority: .utility) { try? Self.run(helper: helper, args: ["check", "--current", current]) }.value
            guard let self else { return }
            self.checking = false
            guard let result else {
                if manual { self.feedback = tr("Не удалось проверить обновления") }
                return
            }
            do {
                let latest = try JSONDecoder().decode(ReleaseInfo?.self, from: result)
                let changed = self.offer?.version != latest?.version
                self.offer = latest
                guard let latest else {
                    if manual { self.feedback = tr("Установлена последняя версия") }
                    return
                }
                if !manual && UserDefaults.standard.bool(forKey: "autoUpdateMiLoadly") && self.attempted != latest.version {
                    self.attempted = latest.version
                    self.install(latest)
                } else if !latest.required && (manual || changed) { self.prompt = latest }
            } catch {
                if manual { self.feedback = tr("Не удалось проверить обновления") }
            }
        }
    }
    fileprivate func install(_ release: ReleaseInfo) {
        guard !downloading, let helper else { return }
        downloading = true
        failure = false
        let current = current
        let target = Bundle.main.bundleURL.path
        let pid = String(ProcessInfo.processInfo.processIdentifier)
        Task { [weak self] in
            let result = await Task.detached(priority: .utility) { try? Self.run(helper: helper, args: ["apply", "--current", current, "--version", release.version, "--target", target, "--pid", pid]) }.value
            self?.downloading = false
            if result != nil { NSApplication.shared.terminate(nil) }
            else { self?.failure = true }
        }
    }
}

private struct RequiredUpdateView: View {
    let release: ReleaseInfo
    @ObservedObject var watcher: ReleaseWatcher

    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.largeTitle)
                .foregroundStyle(.orange)
            Text(tr("Требуется обновление")).font(.title2).bold()
            Text(verbatim: release.summary)
                .multilineTextAlignment(.center)
            Text(tr("Эта версия больше не поддерживается. Обновитесь, чтобы продолжить."))
                .font(.callout)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
            if watcher.downloading {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(tr("Обновление загружается…"))
                }
            } else if watcher.failure {
                Text(tr("Не удалось подготовить обновление")).foregroundStyle(.orange)
            }
            HStack(spacing: 12) {
                Button(tr("Выйти")) { NSApplication.shared.terminate(nil) }
                Button(watcher.failure ? tr("Повторить") : tr("Обновить")) { watcher.install(release) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(watcher.downloading)
            }
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(.background)
    }
}

struct ReleaseAwareView<Content: View>: View {
    @StateObject private var watcher = ReleaseWatcher()
    let content: Content
    var body: some View {
        Group {
            if let release = watcher.offer, release.required {
                RequiredUpdateView(release: release, watcher: watcher)
            } else {
                content
                    .environmentObject(watcher)
                    .onAppear { watcher.check() }
                    .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in watcher.check() }
                    .onReceive(Timer.publish(every: 900, on: .main, in: .common).autoconnect()) { _ in watcher.check() }
                    .alert(Text("MiLoadly"), isPresented: Binding(get: { watcher.feedback != nil }, set: { if !$0 { watcher.feedback = nil } })) {
                        Button(tr("OK")) { watcher.feedback = nil }
                    } message: { Text(verbatim: watcher.feedback ?? "") }
                    .alert(item: $watcher.prompt) { release in
                        Alert(title: Text(tr("Доступно обновление")),
                              message: Text(verbatim: release.summary),
                              primaryButton: .default(Text(tr("Обновить"))) { watcher.install(release) },
                              secondaryButton: .cancel(Text(tr("Позже"))))
                    }
                    .overlay(alignment: .bottom) {
                        if watcher.downloading {
                            HStack { ProgressView().controlSize(.small); Text(tr("Обновление загружается…")) }
                                .padding(12).background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10)).padding()
                        }
                    }
                    .overlay(alignment: .bottom) {
                        if watcher.failure {
                            HStack {
                                Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange)
                                Text(tr("Не удалось подготовить обновление"))
                                Button(tr("OK")) { watcher.failure = false }
                            }.padding(12).background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10)).padding()
                        }
                    }
            }
        }
    }
}
