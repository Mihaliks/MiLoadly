import AppKit
import SwiftUI

// Off-screen, synthetic data only: never opens a window or reads the real user account/phone.
@main
struct SmokeRender {
    @MainActor static func main() throws {
        let args = CommandLine.arguments
        guard args.count == 6, let w = Double(args[3]), let h = Double(args[4]) else {
            fatalError("fixture.json output.png width height light|dark")
        }
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        if let icon = NSImage(contentsOfFile: "gui/Assets/AppIcon.png") { app.applicationIconImage = icon }
        let data = try Data(contentsOf: URL(fileURLWithPath: args[1]))
        let status = try JSONDecoder().decode(MiLoadlyStatus.self, from: data)
        let client = MiLoadlyClient(previewStatus: status)
        let lang = ProcessInfo.processInfo.environment["MILOADLY_RENDER_LANG"] ?? "ru"
        let isSettings = ProcessInfo.processInfo.environment["MILOADLY_RENDER_SETTINGS"] == "1"
        let preview: AnyView
        if ProcessInfo.processInfo.environment["MILOADLY_RENDER_HELP"] == "1" {
            preview = AnyView(ExplanationContent(title: "Сертификаты", explanation: certificateExplanation))
        } else if isSettings, let settings = status.settings { preview = AnyView(SettingsPanel(settings: settings, close: {})) }
        else { preview = AnyView(ContentView()) }
        let content = preview.environmentObject(client).environmentObject(ReleaseWatcher())
            .environment(\.locale, Locale(identifier: lang))
            .environment(\.colorScheme, args[5] == "dark" ? .dark : .light)
        let view = NSHostingView(rootView: content)
        view.appearance = NSAppearance(named: args[5] == "dark" ? .darkAqua : .aqua)
        view.frame = NSRect(x: 0, y: 0, width: w, height: h)
        view.layoutSubtreeIfNeeded()
        guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { fatalError("render failed") }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        guard let png = bitmap.representation(using: .png, properties: [:]) else { fatalError("PNG failed") }
        try png.write(to: URL(fileURLWithPath: args[2]))
    }
}
