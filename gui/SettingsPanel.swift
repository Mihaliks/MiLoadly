import SwiftUI
import AppKit

struct SettingsPanel: View {
    @EnvironmentObject var client: MiLoadlyClient
    let settings: MiLoadlySettings
    let close: () -> Void
    @State private var language: String
    @State private var mode: String
    @State private var hour: Int
    @State private var folder: String
    @State private var resetFolder = false

    init(settings: MiLoadlySettings, close: @escaping () -> Void) {
        self.settings = settings
        self.close = close
        _language = State(initialValue: settings.language)
        _mode = State(initialValue: settings.renew_mode)
        _hour = State(initialValue: settings.renew_hour ?? -1)
        _folder = State(initialValue: settings.apps_dir)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            HStack {
                Text(tr("Настройки")).font(.system(size: 17, weight: .semibold)).tracking(-0.2)
                Spacer()
                Button { close() } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary) }
                    .buttonStyle(.plain).accessibilityLabel(tr("Закрыть"))
            }
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Label(tr("Язык"), systemImage: "globe").font(.system(size: 12.5, weight: .medium))
                    Spacer()
                    Picker(tr("Язык"), selection: $language) {
                        Text(tr("Как в системе")).tag("system")
                        Text(verbatim: "Русский").tag("ru")
                        Text("English").tag("en")
                        Text("Deutsch").tag("de")
                        Text("Español").tag("es")
                        Text("Français").tag("fr")
                    }.labelsHidden().pickerStyle(.menu).frame(width: 183)
                }
                Divider()
                HStack(alignment: .center) {
                    Label(tr("Автопродление"), systemImage: "clock.arrow.circlepath").font(.system(size: 12.5, weight: .medium))
                    Spacer(minLength: 4)
                    Picker(tr("Режим"), selection: $mode) {
                        Text(tr("Автоматически")).tag("adaptive")
                        Text(tr("Каждый день")).tag("daily")
                        Text(tr("За 3 дня до срока")).tag("before_3_days")
                        Text(tr("За 1 день до срока")).tag("before_1_day")
                    }.labelsHidden().pickerStyle(.menu).frame(width: 183)
                }
                if mode == "adaptive" {
                    Text(tr("Короткие подписи — ежедневно; долгие — за 3 дня до срока."))
                        .font(.system(size: 10.5)).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
                if mode == "adaptive" || mode == "daily" {
                    HStack {
                        Text(tr("Время продления")).font(.system(size: 11.5)).foregroundStyle(.secondary)
                        Spacer()
                        Picker(tr("Время продления"), selection: $hour) {
                            Text(tr("В любое время")).tag(-1)
                            ForEach(0..<24, id: \.self) { value in Text(String(format: "%02d:00", value)).tag(value) }
                        }.labelsHidden().pickerStyle(.menu).frame(width: 183)
                    }
                }
                Text(tr("Если iPhone не на связи, продление произойдёт при следующем подключении."))
                    .font(.system(size: 10.5)).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                Divider()
                Label(tr("Папка IPA"), systemImage: "folder").font(.system(size: 12.5, weight: .medium))
                HStack(spacing: 5) {
                    Image(systemName: "folder.fill").foregroundStyle(Color.accentColor)
                    Text(folder).font(.system(size: 11, design: .monospaced)).lineLimit(1).truncationMode(.middle).help(folder).textSelection(.enabled)
                    Spacer(minLength: 0)
                }.padding(8).background(Color.primary.opacity(0.055), in: RoundedRectangle(cornerRadius: 7))
                HStack {
                    Button(tr("Выбрать папку…")) { chooseFolder() }.buttonStyle(.bordered).controlSize(.small)
                    Spacer()
                    Button(tr("По умолчанию")) { folder = settings.default_apps_dir; resetFolder = true }
                        .buttonStyle(.plain).foregroundStyle(Color.accentColor).font(.system(size: 11.5))
                }
                Text(tr("Новые IPA будут добавляться и отслеживаться здесь. Старые файлы не перемещаются и не удаляются."))
                    .font(.system(size: 10.5)).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }.padding(11).background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: 10))
                .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(Color.primary.opacity(0.10), lineWidth: 0.8) }
            HStack {
                Spacer()
                Button(tr("Отмена"), action: close).keyboardShortcut(.cancelAction)
                Button(tr("Сохранить")) {
                    client.saveSettings(language: language, mode: mode, hour: hour >= 0 ? hour : nil,
                                        appsDir: folder == settings.apps_dir ? nil : folder, resetFolder: resetFolder)
                    close()
                }.buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
            }
        }.padding(15).frame(width: 430, alignment: .leading)
            .background(Color(nsColor: .underPageBackgroundColor))
    }

    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.title = tr("Выбрать папку…")
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.directoryURL = URL(fileURLWithPath: folder, isDirectory: true)
        if panel.runModal() == .OK, let url = panel.url {
            folder = url.path
            resetFolder = false
        }
    }
}
