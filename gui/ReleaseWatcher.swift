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
    var id: String { version }
}

@MainActor final class ReleaseWatcher: ObservableObject {
    @Published fileprivate var offer: ReleaseInfo?
    @Published fileprivate var failure = false
    @Published fileprivate var downloading = false
    private var checked = false
    private let current = Bundle.main.object(forInfoDictionaryKey: "MiLoadlyReleaseVersion") as? String ?? "0.5.0-beta.4"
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
    func check() {
        guard !checked, let helper, FileManager.default.isExecutableFile(atPath: helper.path) else { return }
        checked = true
        let current = current
        Task { [weak self] in
            let result = await Task.detached(priority: .utility) { try? Self.run(helper: helper, args: ["check", "--current", current]) }.value
            if let result, let parsed = try? JSONDecoder().decode(ReleaseInfo?.self, from: result) { self?.offer = parsed }
        }
    }
    fileprivate func install(_ release: ReleaseInfo) {
        guard !downloading, let helper else { return }
        downloading = true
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

struct ReleaseAwareView<Content: View>: View {
    @StateObject private var watcher = ReleaseWatcher()
    let content: Content
    var body: some View {
        content
            .onAppear { watcher.check() }
            .alert(item: $watcher.offer) { release in
                Alert(title: Text(tr("Доступно обновление")),
                      message: Text(String.localizedStringWithFormat(tr("Версия %@ будет загружена из официального релиза GitHub."), release.version)),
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
