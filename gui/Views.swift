import SwiftUI
import AppKit
import UniformTypeIdentifiers
import Combine

private func tr(_ value: String) -> String { NSLocalizedString(value, comment: "MiLoadly") }

private func expiryText(_ days: Double?) -> String {
    guard let days else { return "" }
    if days <= 0 { return tr("Срок истёк") }
    if days < 1.0 / 24 { return String.localizedStringWithFormat(tr("%lld мин"), Int64(max(1, days * 1440))) }
    if days < 1 { return String.localizedStringWithFormat(tr("%lld ч"), Int64(max(1, days * 24))) }
    return String.localizedStringWithFormat(tr("%lld дн."), Int64(days))
}

private struct ExplanationBadge: View {
    let title: LocalizedStringKey
    let explanation: LocalizedStringKey
    @State private var showsExplanation = false
    var body: some View {
        Button { showsExplanation.toggle() } label: {
            Image(systemName: "exclamationmark.circle")
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.secondary)
                .contentShape(Rectangle())
                .padding(3)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
        .popover(isPresented: $showsExplanation, arrowEdge: .bottom) {
            VStack(alignment: .leading, spacing: 9) {
                Text(title).font(.system(size: 14, weight: .semibold))
                Text(explanation).font(.system(size: 12)).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }.padding(16).frame(width: 290, alignment: .leading)
        }
    }
}

private struct Surface: ViewModifier {
    var selected = false
    func body(content: Content) -> some View {
        content.background {
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(selected ? Color.accentColor.opacity(0.10) : Color.primary.opacity(0.035))
        }.overlay {
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(selected ? Color.accentColor.opacity(0.30) : Color.primary.opacity(0.08), lineWidth: 1)
                .allowsHitTesting(false)
        }
    }
}

private func daysColor(_ days: Double?) -> Color {
    guard let days else { return .secondary }
    if days <= 1 { return .red }
    if days <= 3 { return .orange }
    return .green
}

private func deviceDaysColor(_ app: MiLoadlyDeviceApp) -> Color {
    guard let exp = app.profile_expiry else { return .secondary }
    let days = (exp - Date().timeIntervalSince1970) / 86400.0
    return daysColor(days)
}

private func limitValue(_ active: Int, _ limit: Int) -> String {
    limit > 0 ? "\(active)/\(limit)" : "\(active)"
}

private func timeString(_ timestamp: Double) -> String {
    guard timestamp > 0 else { return "—" }
    return DateFormatter.localizedString(from: Date(timeIntervalSince1970: timestamp), dateStyle: .none, timeStyle: .short)
}

private enum IconCache {
    static let images: NSCache<NSString, NSImage> = {
        let cache = NSCache<NSString, NSImage>()
        cache.countLimit = 128
        cache.totalCostLimit = 16 * 1024 * 1024
        return cache
    }()
    static func image(_ path: String) -> NSImage? {
        let key = path as NSString
        if let image = images.object(forKey: key) { return image }
        guard let image = NSImage(contentsOfFile: path) else { return nil }
        images.setObject(image, forKey: key, cost: max(1, Int(image.size.width * image.size.height * 4)))
        return image
    }
}

private struct AppIconView: View {
    let path: String?
    let name: String
    var size: CGFloat = 32

    var body: some View {
        if let path, !path.isEmpty, let image = IconCache.image(path) {
            Image(nsImage: image)
                .resizable()
                .interpolation(.high)
                .frame(width: size, height: size)
                .clipShape(RoundedRectangle(cornerRadius: size * 0.23, style: .continuous))
        } else {
            ZStack {
                RoundedRectangle(cornerRadius: size * 0.23, style: .continuous)
                    .fill(Color.accentColor.opacity(0.18))
                Text(String(name.prefix(1)).uppercased())
                    .font(.system(size: size * 0.45, weight: .semibold))
                    .foregroundStyle(Color.accentColor)
            }
            .frame(width: size, height: size)
        }
    }
}

struct ContentView: View {
    @EnvironmentObject var client: MiLoadlyClient
    @State private var showLimitDetails = false
    private let refreshTimer = Timer.publish(every: 10, on: .main, in: .common).autoconnect()

    private var autoRenew: Binding<Bool> {
        Binding(get: { client.autoRenew }, set: { value in client.setAutoRenew(value) })
    }

    private var autoUpdate: Binding<Bool> {
        Binding(get: { client.autoUpdate }, set: { value in client.setAutoUpdate(value) })
    }

    private var hasInstalledApps: Bool {
        guard let status = client.status else { return false }
        return status.devices.contains { device in
            device.apps.contains { $0.managed ?? true }
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Text("MiLoadly").font(.system(size: 19, weight: .semibold))
                if client.busy { ProgressView().controlSize(.small) }
                Spacer()
                Toggle("Автопродление", isOn: autoRenew)
                    .toggleStyle(.switch).controlSize(.small)
                    .disabled(client.status == nil || client.busy)
                    .help("Переподписывает установленную версию до окончания срока подписи, когда iPhone доступен")
                HStack(spacing: 2) {
                    Toggle("Обновление", isOn: autoUpdate)
                        .toggleStyle(.switch).controlSize(.small)
                        .disabled(client.status == nil || client.busy)
                    ExplanationBadge(title: "Автоматическое обновление", explanation: "Если в папке IPA появится более новая версия или ты импортируешь её кнопкой «Добавить IPA», MiLoadly заменит уже установленную версию на доступном iPhone автоматически. Новые приложения всегда требуют подтверждения.")
                }
                Button { client.load(refreshLimits: true) } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .buttonStyle(.borderless)
                .disabled(client.busy)
                .help("Обновить состояние и лимиты")
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 12)
            Divider()
            if let status = client.status, !status.agent_running {
                HStack(spacing: 8) {
                    Image(systemName: "clock.badge.exclamationmark").foregroundStyle(.orange)
                    Text("Фоновое продление не включено").font(.system(size: 12, weight: .medium))
                    Spacer()
                    Button("Запустить агент") { client.enableAgent() }
                        .controlSize(.small).disabled(client.busy)
                }.padding(.horizontal, 18).padding(.vertical, 9)
                Divider()
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    limitsSection
                    accountsSection
                    appsSection
                    devicesSection
                }
                .padding(18)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            if let message = client.message {
                Divider()
                HStack {
                    Text(tr(message)).font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(3).textSelection(.enabled)
                    Spacer()
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 8)
            }
        }
        .background(Color(nsColor: .windowBackgroundColor))
        .onAppear { client.load() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            client.refresh()
        }
        .onReceive(refreshTimer) { _ in
            if NSApp.isActive { client.refresh() }
        }
    }

    private var limitsSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Лимиты").font(.system(size: 13, weight: .semibold)).foregroundStyle(.secondary)
                Spacer()
                if let limits = client.status?.limits {
                    Text("обновлено \(timeString(limits.fetched_at))")
                        .font(.system(size: 11)).foregroundStyle(.secondary)
                }
            }
            if let limits = client.status?.limits {
                HStack(alignment: .top, spacing: 10) {
                    limitCard(
                        title: "Сертификаты", explanation: "Сертификат — ключ разработчика для подписи. Один сертификат может подписывать много приложений. Apple ограничивает число активных сертификатов каждого типа; отзыв сертификата может нарушить работу подписанных им приложений.",
                        active: limits.certificates.active, total: limits.certificates.limit,
                        subtitle: limits.certificates.by_type.map { "\($0.name) \($0.active)/\($0.limit)" }.joined(separator: " · ").isEmpty
                            ? String.localizedStringWithFormat(tr("активно %lld"), Int64(limits.certificates.active))
                            : limits.certificates.by_type.map { "\($0.name) \($0.active)/\($0.limit)" }.joined(separator: " · "),
                        color: limits.certificates.free > 0 ? .green : .orange
                    )
                    limitCard(
                        title: "Устройства", explanation: "Это число iPhone и других устройств, зарегистрированных в выбранной команде Apple. Каждый уникальный телефон занимает один слот. Лимит не зависит от числа установленных на нём приложений.",
                        active: limits.devices.active, total: limits.devices.limit,
                        subtitle: deviceLimitSubtitle(limits),
                        color: limits.devices.free > 0 ? .green : .orange
                    )
                    limitCard(
                        title: "App ID", explanation: "App ID — уникальный идентификатор приложения в команде Apple. Само приложение и его расширения могут занимать отдельные App ID. Это не число приложений на iPhone. Повторная подпись того же идентификатора обычно не требует нового App ID.",
                        active: limits.app_ids.active, total: limits.app_ids.limit,
                        subtitle: limits.app_ids.limit > 0 ? String.localizedStringWithFormat(tr("свободно %lld"), Int64(limits.app_ids.free)) : tr("без недельного лимита"),
                        color: limits.app_ids.free > 0 || limits.app_ids.limit == 0 ? .green : .orange
                    )
                }
                HStack(spacing: 6) {
                    Text(limits.email).font(.system(size: 11.5, weight: .medium))
                    Text(limits.is_free ? "Free Personal Team" : "Apple Developer Program")
                        .font(.system(size: 11.5)).foregroundStyle(.secondary)
                    if limits.is_free {
                        Text("· профиль, устройства и App ID живут 7 дней")
                            .font(.system(size: 11.5)).foregroundStyle(.secondary)
                    }
                    Spacer()
                }
                DisclosureGroup("Подробности", isExpanded: $showLimitDetails) {
                    Text(limitsDetail(limits).isEmpty ? tr("Нет данных") : limitsDetail(limits))
                        .font(.system(size: 11.5)).foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
                        .padding(.top, 5)
                }.font(.system(size: 12))
                if let err = limits.error, !err.isEmpty {
                    Text(err).font(.system(size: 11.5)).foregroundStyle(.orange)
                }
            } else {
                Text(tr(client.status?.login_needed == true ? "Войди в Apple ID, чтобы увидеть лимиты" : (client.busy ? "Считаем лимиты Apple ID…" : "Лимиты пока недоступны. Нажми ↻")))
                    .font(.system(size: 12)).foregroundStyle(.secondary)
            }
        }
    }

    private func limitCard(title: LocalizedStringKey, explanation: LocalizedStringKey, active: Int, total: Int, subtitle: String, color: Color) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 4) {
                Text(title).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.secondary)
                Spacer(minLength: 0)
                ExplanationBadge(title: title, explanation: explanation)
            }
            Text(limitValue(active, total)).font(.system(size: 22, weight: .semibold, design: .rounded)).foregroundStyle(color)
                .monospacedDigit()
            if total > 0 {
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule().fill(Color.primary.opacity(0.08))
                        Capsule().fill(color).frame(width: geo.size.width * min(1, max(0, Double(active) / Double(total))))
                    }
                }.frame(height: 3).accessibilityHidden(true)
            } else { Color.clear.frame(height: 3) }
            Text(subtitle).font(.system(size: 10.5)).foregroundStyle(.secondary).lineLimit(2).frame(minHeight: 26, alignment: .topLeading)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .modifier(Surface())
    }

    private func deviceLimitSubtitle(_ limits: MiLoadlyLimits) -> String {
        let text: String
        if let nearest = limits.devices.items.compactMap({ item -> (String, Double)? in
            guard let exp = item.expires else { return nil }
            return (item.expires_text, exp)
        }).min(by: { $0.1 < $1.1 }) {
            text = String.localizedStringWithFormat(tr("ближайшая до %@"), nearest.0)
        } else {
            text = String.localizedStringWithFormat(tr("свободно %lld"), Int64(limits.devices.free))
        }
        return text
    }

    private func limitsDetail(_ limits: MiLoadlyLimits) -> String {
        var rows: [String] = []
        for item in limits.devices.items {
            rows.append("\(item.name)\(item.device_class.isEmpty ? "" : " (\(item.device_class))")\(item.expires_text.isEmpty ? "" : " — до \(item.expires_text)")")
        }
        for item in limits.certificates.by_type {
            rows.append("\(item.name): \(item.active)/\(item.limit), " + String.localizedStringWithFormat(tr("свободно %lld"), Int64(item.free)))
        }
        for item in limits.app_ids.items {
            rows.append("App ID: \(item.name) — \(item.identifier)")
        }
        return rows.joined(separator: "\n")
    }

    private var accountsSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Аккаунты").font(.system(size: 13, weight: .semibold)).foregroundStyle(.secondary)
                Spacer()
                if let status = client.status, !status.accounts.isEmpty {
                    Button { client.openLoginInTerminal() } label: {
                        Label("Добавить Apple ID", systemImage: "plus")
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .help("Добавить Apple ID")
                }
            }
            if let status = client.status {
                if status.accounts.isEmpty {
                    Button("Войти по Apple ID") { client.openLoginInTerminal() }
                        .buttonStyle(.bordered)
                } else {
                    VStack(spacing: 4) {
                        ForEach(status.accounts) { account in
                            Button {
                                client.switchAccount(account.email)
                            } label: {
                                HStack(spacing: 10) {
                                    Image(systemName: account.selected ? "checkmark.circle.fill" : "circle")
                                        .foregroundStyle(account.selected ? Color.accentColor : Color.secondary)
                                    Text(account.email).font(.system(size: 13.5, weight: account.selected ? .medium : .regular))
                                    if !account.team.isEmpty {
                                        Text(account.team).font(.system(size: 11, design: .monospaced)).foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 8)
                                .modifier(Surface(selected: account.selected))
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .disabled(client.busy)
                        }
                    }
                }
            } else {
                ProgressView().controlSize(.small)
            }
        }
    }

    private var appsSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Приложения").font(.system(size: 13, weight: .semibold)).foregroundStyle(.secondary)
                Spacer()
                Button { client.revealQueue() } label: { Image(systemName: "folder") }
                    .buttonStyle(.borderless).help("Открыть папку IPA")
                Button { chooseIPA() } label: {
                    Label("Добавить IPA", systemImage: "plus")
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .help("Добавить IPA")
                .disabled(client.busy)
            }
            if let status = client.status {
                if status.apps.isEmpty {
                    Button { chooseIPA() } label: {
                        VStack(spacing: 6) {
                            Image(systemName: "arrow.down.doc").font(.system(size: 22)).foregroundStyle(.secondary)
                            Text("Перетащи IPA сюда или выбери файл").font(.system(size: 12))
                        }.frame(maxWidth: .infinity).padding(25)
                    }.buttonStyle(.plain).disabled(client.busy)
                } else {
                    LazyVStack(spacing: 6) {
                        ForEach(status.apps) { app in
                            appRow(app)
                        }
                    }
                }
                HStack(spacing: 10) {
                    if !status.devices.isEmpty {
                        Picker("Устройство", selection: $client.selectedDevice) {
                            Text("Выбери iPhone").tag(String?.none)
                            ForEach(status.devices) { device in
                                Text(device.name + (device.online ? "" : " (" + tr("не на связи") + ")")).tag(Optional(device.udid))
                            }
                        }.pickerStyle(.menu).frame(maxWidth: 250).disabled(client.busy)
                    }
                    Spacer()
                    Button {
                        client.installSelected()
                    } label: {
                        Label("Установить выбранные", systemImage: "arrow.down.circle.fill")
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(client.selected.isEmpty || client.busy || (status.devices.count > 1 && client.selectedDevice == nil))
                }
                .padding(.top, 2)
            }
        }
        .dropDestination(for: URL.self) { urls, _ in
            let files = urls.filter { $0.isFileURL && $0.pathExtension.lowercased() == "ipa" }
            guard !client.busy, !files.isEmpty else { return false }
            client.addIPAs(files.map(\.path))
            return true
        }
    }

    private func appRow(_ app: MiLoadlyWatchedApp) -> some View {
        HStack(spacing: 12) {
            Toggle("", isOn: Binding(
                get: { client.selected.contains(app.bundle_id) },
                set: { on in
                    if on { client.selected.insert(app.bundle_id) } else { client.selected.remove(app.bundle_id) }
                }))
                .labelsHidden()
                .toggleStyle(.checkbox)
                .disabled(client.busy)
            AppIconView(path: app.icon, name: app.name, size: 34)
            HStack(spacing: 7) {
                Text(app.name).font(.system(size: 14, weight: .medium)).lineLimit(1).help(app.bundle_id)
                Text("\(app.version) (\(app.build))").font(.system(size: 11.5)).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            HStack(spacing: 8) {
                if let pending = app.pending {
                    switch pending.status {
                    case "waiting": Text("ждёт").font(.system(size: 11.5)).foregroundStyle(.secondary)
                    case "approved": Text("подтверждено").font(.system(size: 11.5)).foregroundStyle(Color.accentColor)
                    case "dismissed": Text("отложено").font(.system(size: 11.5)).foregroundStyle(.secondary)
                    default: EmptyView()
                    }
                }
                if let summary = installedSummary(app) {
                    Text(summary.text)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(daysColor(summary.days))
                }
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .modifier(Surface())
        .contextMenu {
            if app.pending != nil {
                Button("Отложить обновление") { client.dismiss(app.bundle_id) }
            }
        }
    }

    private func installedSummary(_ app: MiLoadlyWatchedApp) -> (text: String, days: Double?)? {
        guard !app.installed.isEmpty else { return nil }
        if let best = app.installed.min(by: { ($0.days_left ?? 9999) < ($1.days_left ?? 9999) }), !best.left_text.isEmpty {
            return (expiryText(best.days_left), best.days_left)
        }
        return nil
    }

    private var devicesSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Устройства").font(.system(size: 13, weight: .semibold)).foregroundStyle(.secondary)
                Spacer()
                if hasInstalledApps {
                    Button {
                        client.renewNow()
                    } label: {
                        Label("Продлить сейчас", systemImage: "arrow.triangle.2.circlepath")
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(client.busy)
                }
            }
            if let status = client.status {
                if status.devices.isEmpty {
                    Text("Нет устройств").font(.system(size: 12)).foregroundStyle(.secondary)
                } else {
                    LazyVStack(spacing: 8) {
                        ForEach(status.devices) { device in
                            deviceCard(device)
                        }
                    }
                }
            }
        }
    }

    private func deviceCard(_ device: MiLoadlyDevice) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Image(systemName: device.online && device.transport.hasPrefix("wifi") ? "wifi" : "iphone")
                    .foregroundStyle(device.online ? Color.accentColor : Color.secondary)
                Text(device.name).font(.system(size: 14, weight: .medium)).lineLimit(1)
                if !device.online { Text("Не на связи").font(.system(size: 11.5)).foregroundStyle(.secondary) }
                else if device.verified == false { Text("Последние известные данные").font(.system(size: 11)).foregroundStyle(.orange).lineLimit(1) }
                if device.online {
                    Text(device.transport.hasPrefix("wifi") ? "Wi-Fi" : "USB").font(.system(size: 11.5)).foregroundStyle(.secondary)
                }
                if let model = device.model, !model.isEmpty {
                    Text(model).font(.system(size: 11.5)).foregroundStyle(.secondary).lineLimit(1)
                }
                if let version = device.system, !version.isEmpty { Text(version).font(.system(size: 11.5)).foregroundStyle(.secondary) }
                if device.developer_mode == false && device.online { Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange).help("На iPhone выключен режим разработчика") }
                Spacer()
                if let count = device.sideloaded_count {
                    Text("приложений \(limitValue(count, device.sideloaded_limit ?? 0))")
                        .font(.system(size: 11.5))
                        .foregroundStyle(device.sideloaded_limit == 3 && count >= 3 ? Color.orange : Color.secondary)
                }
            }
            if device.apps.isEmpty {
                Text(tr(device.online ? "Нет sideload-приложений" : "Приложения появятся при подключении"))
                    .font(.system(size: 11.5)).foregroundStyle(.secondary)
                    .padding(.leading, 24)
            }
            ForEach(device.apps) { app in
                HStack(spacing: 8) {
                    AppIconView(path: app.icon, name: app.name, size: 28)
                    Text(app.name).font(.system(size: 13))
                    Text(app.version).font(.system(size: 11.5)).foregroundStyle(.secondary)
                    if app.managed == false {
                        Text("с телефона").font(.system(size: 10.5)).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if !app.left_text.isEmpty {
                        Text(expiryText(app.days_left))
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(deviceDaysColor(app))
                    }
                }
                .help(appHelp(app))
                .padding(.leading, 16)
            }
        }
        .padding(10)
        .modifier(Surface())
    }

    private func appHelp(_ app: MiLoadlyDeviceApp) -> String {
        var lines: [String] = []
        if let account = app.account, !account.isEmpty {
            lines.append("Apple ID: \(account)")
        }
        if !app.next_refresh_text.isEmpty && app.next_refresh_text != "—" {
            lines.append(String.localizedStringWithFormat(tr("Следующее продление: %@"), app.next_refresh_text))
        }
        if !app.last_error.isEmpty {
            lines.append(String.localizedStringWithFormat(tr("Ошибка: %@"), app.last_error))
        }
        return lines.joined(separator: "\n")
    }

    private func chooseIPA() {
        let panel = NSOpenPanel()
        panel.title = "IPA"
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        if let type = UTType(filenameExtension: "ipa") {
            panel.allowedContentTypes = [type]
        }
        if panel.runModal() == .OK {
            client.addIPAs(panel.urls.map(\.path))
        }
    }
}
