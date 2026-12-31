import SwiftUI

@main
struct MiLoadlyApp: App {
    @StateObject private var client = MiLoadlyClient()

    var body: some Scene {
        WindowGroup("MiLoadly") {
            ReleaseAwareView(content: ContentView())
                .environmentObject(client)
                .frame(minWidth: 620, minHeight: 520)
        }
        .defaultSize(width: 760, height: 680)
        .commands {
            CommandGroup(replacing: .newItem) {}
        }
    }
}
