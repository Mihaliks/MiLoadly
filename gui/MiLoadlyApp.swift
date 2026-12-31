import SwiftUI

@main
struct MiLoadlyApp: App {
    @StateObject private var client = MiLoadlyClient()

    var body: some Scene {
        WindowGroup("MiLoadly") {
            ReleaseAwareView(content: ContentView())
                .environmentObject(client)
                .environment(\.locale, client.uiLocale)
                .frame(minWidth: 620, minHeight: 460)
        }
        .defaultSize(width: 800, height: 500)
        .commands {
            CommandGroup(replacing: .newItem) {}
        }
    }
}
