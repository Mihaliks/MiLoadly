import SwiftUI
import AppKit
import UniformTypeIdentifiers
import Combine

let miLoadlyLanguages = ["system", "ru", "en", "de", "es", "fr"]
func resolvedLanguage(_ selected: String) -> String {
    if selected != "system", miLoadlyLanguages.contains(selected) { return selected }
    let preferred = Locale.preferredLanguages.first ?? "en"
    let raw = preferred.split(whereSeparator: { $0 == "-" || $0 == "_" }).first.map(String.init) ?? "en"
    return miLoadlyLanguages.contains(raw) && raw != "system" ? raw : "en"
}
func tr(_ value: String) -> String {
    let selected = ProcessInfo.processInfo.environment["MILOADLY_RENDER_LANG"] ?? UserDefaults.standard.string(forKey: "MiLoadlyUILanguage") ?? "system"
    let language = resolvedLanguage(selected)
    if let path = Bundle.main.path(forResource: language, ofType: "lproj"), let bundle = Bundle(path: path) {
        return bundle.localizedString(forKey: value, value: value, table: nil)
    }
    return value
}

private func expiryText(_ days: Double?) -> String {
    guard let days else { return "" }
    if days <= 0 { return tr("Срок истёк") }
    if days < 1.0 / 24 { return String.localizedStringWithFormat(tr("%lld мин"), Int64(max(1, days * 1440))) }
    if days < 1 { return String.localizedStringWithFormat(tr("%lld ч"), Int64(max(1, days * 24))) }
    return String.localizedStringWithFormat(tr("%lld дн."), Int64(days))
}

private struct ExplanationBadge: View {
    let title: String
    let explanation: String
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
        .accessibilityLabel(tr(title))
        .popover(isPresented: $showsExplanation, arrowEdge: .bottom) {
            ExplanationContent(title: title, explanation: explanation)
        }
    }
}

let certificateExplanation = "Сертификат — ключ разработчика для подписи. Один сертификат может подписывать много приложений. Apple ограничивает число активных сертификатов каждого типа; отзыв сертификата может нарушить работу подписанных им приложений."

struct ExplanationContent: View {
    let title: String
    let explanation: String
    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            Text(tr(title)).font(.system(size: 14, weight: .semibold))
            Text(tr(explanation)).font(.system(size: 12)).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }.padding(16).frame(width: 310, alignment: .leading)
            .background(Color(nsColor: .windowBackgroundColor))
    }
}

private struct Surface: ViewModifier {
    var selected = false
    func body(content: Content) -> some View {
        content.background {
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(selected ? Color.accentColor.opacity(0.07) : Color(nsColor: .controlBackgroundColor))
        }.overlay {
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(selected ? Color.accentColor.opacity(0.30) : Color.primary.opacity(0.10), lineWidth: 0.8)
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
    @EnvironmentObject private var releases: ReleaseWatcher
    @EnvironmentObject var client: MiLoadlyClient
    @State private var showLimitDetails = false
    @State private var showSettings = false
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
                Text("MiLoadly").font(.system(size: 18, weight: .semibold)).tracking(-0.5)
                Button { releases.showOffer() } label: {
                    if releases.working { ProgressView().controlSize(.small) }
                    else { Image(systemName: releases.available ? "arrow.down.circle.fill" : "arrow.down.circle")
                        .font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(releases.available ? Color.accentColor : Color.secondary) }
                }
                .buttonStyle(.plain)
                .disabled(client.busy || releases.working)
                .help(releases.version.map { "MiLoadly " + $0 } ?? tr("Проверить обновления MiLoadly"))
                .accessibilityLabel(tr("Проверить обновления MiLoadly"))
                if client.busy { ProgressView().controlSize(.small) }
                Spacer()
                Toggle(tr("Автопродление"), isOn: autoRenew)
                    .toggleStyle(.switch).controlSize(.small)
                    .disabled(client.status == nil || client.busy)
                    .help(tr("Переподписывает установленную версию до окончания срока подписи, когда iPhone доступен"))
                HStack(spacing: 2) {
                    Toggle(tr("Обновление"), isOn: autoUpdate)
                        .toggleStyle(.switch).controlSize(.small)
                        .disabled(client.status == nil || client.busy)
                    ExplanationBadge(title: "Автоматическое обновление", explanation: "Автообновление — это автоустановка: если в папке IPA появится более новая версия или ты импортируешь её кнопкой «Добавить IPA», MiLoadly сам установит новую версию уже установленного приложения на доступном iPhone. Новые приложения всегда требуют подтверждения.")
                }
                Button { client.load(refreshLimits: true) } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .buttonStyle(.borderless)
                .disabled(client.busy)
                .help(tr("Обновить состояние и лимиты"))
                Button { showSettings.toggle() } label: { Image(systemName: "gearshape") }
                    .buttonStyle(.borderless).help(tr("Настройки")).accessibilityLabel(tr("Настройки"))
                    .disabled(client.status?.settings == nil || client.busy)
                    .popover(isPresented: $showSettings, arrowEdge: .bottom) {
                        if let settings = client.status?.settings {
                            SettingsPanel(settings: settings) { showSettings = false }.environmentObject(client)
                        }
                    }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .background(Color(nsColor: .windowBackgroundColor))
            Divider()
            if let status = client.status, !status.agent_running {
                HStack(spacing: 8) {
                    Image(systemName: "clock.badge.exclamationmark").foregroundStyle(.orange)
                    Text(tr("Фоновое продление не включено")).font(.system(size: 12, weight: .medium))
                    Spacer()
                    Button(tr("Запустить агент")) { client.enableAgent() }
                        .controlSize(.small).disabled(client.busy)
                }.padding(.horizontal, 14).padding(.vertical, 6)
                Divider()
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    limitsSection
                    ViewThatFits(in: .horizontal) {
                        HStack(alignment: .top, spacing: 15) {
                            appsSection.frame(minWidth: 365, maxWidth: .infinity, alignment: .topLeading)
                            VStack(alignment: .leading, spacing: 14) {
                                accountsSection
                                devicesSection
                            }.frame(minWidth: 295, maxWidth: 330, alignment: .topLeading)
                        }.frame(minWidth: 675, alignment: .topLeading)
                        VStack(alignment: .leading, spacing: 14) {
                            accountsSection
                            appsSection
                            devicesSection
                        }
                    }
                }
                .padding(14)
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
        .background(Color(nsColor: .underPageBackgroundColor))
        .onAppear { client.load() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            client.refresh()
        }
        .onReceive(refreshTimer) { _ in
            if NSApp.isActive { client.refresh() }
        }
    }

    private var limitsSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(tr("Лимиты")).font(.system(size: 13, weight: .semibold)).foregroundStyle(.primary)
                if let limits = client.status?.limits {
                    Text(tr(limits.is_free ? "Free Personal Team" : "Apple Developer Program"))
                        .font(.system(size: 10, weight: .medium)).foregroundStyle(.secondary)
                        .padding(.horizontal, 7).padding(.vertical, 3)
                        .background(Color.primary.opacity(0.06), in: Capsule())
                        .lineLimit(1)
                        .help(limits.is_free ? tr("· профиль, устройства и App ID живут 7 дней") : "Apple Developer Program")
                }
                Spacer(minLength: 4)
                if let limits = client.status?.limits {
                    Text(String.localizedStringWithFormat(tr("обновлено %@"), timeString(limits.fetched_at)))
                        .font(.system(size: 10.5)).foregroundStyle(.secondary)
                    Button { showLimitDetails.toggle() } label: { Label(tr("Подробности"), systemImage: "list.bullet") }
                        .buttonStyle(.bordered).controlSize(.small)
                        .popover(isPresented: $showLimitDetails, arrowEdge: .bottom) {
                            ScrollView {
                                Text(limitsDetail(limits).isEmpty ? tr("Нет данных") : limitsDetail(limits))
                                    .font(.system(size: 12)).foregroundStyle(.secondary).textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading).padding(14)
                            }.frame(width: 350, height: 240)
                        }
                }
            }
            if let limits = client.status?.limits {
                HStack(alignment: .top, spacing: 8) {
                    limitCard(
                        title: "Сертификаты", symbol: "checkmark.seal", explanation: certificateExplanation,
                        active: limits.certificates.active, total: limits.certificates.limit,
                        subtitle: limits.certificates.by_type.map { "\($0.name) \($0.active)/\($0.limit)" }.joined(separator: " · ").isEmpty
                            ? String.localizedStringWithFormat(tr("активно %lld"), Int64(limits.certificates.active))
                            : limits.certificates.by_type.map { "\($0.name) \($0.active)/\($0.limit)" }.joined(separator: " · "),
                        color: limits.certificates.free > 0 ? .green : .orange
                    )
                    limitCard(
                        title: "Устройства", symbol: "iphone", explanation: "Это число iPhone и других устройств, зарегистрированных в выбранной команде Apple. Каждый уникальный телефон занимает один слот. Лимит не зависит от числа установленных на нём приложений.",
                        active: limits.devices.active, total: limits.devices.limit,
                        subtitle: deviceLimitSubtitle(limits),
                        color: limits.devices.free > 0 ? .green : .orange
                    )
                    limitCard(
                        title: "App ID", symbol: "square.stack.3d.up", explanation: "App ID — уникальный идентификатор приложения в команде Apple. Само приложение и его расширения могут занимать отдельные App ID. Это не число приложений на iPhone. Повторная подпись того же идентификатора обычно не требует нового App ID.",
                        active: limits.app_ids.active, total: limits.app_ids.limit,
                        subtitle: limits.app_ids.limit > 0 ? String.localizedStringWithFormat(tr("свободно %lld"), Int64(limits.app_ids.free)) : tr("без недельного лимита"),
                        color: limits.app_ids.free > 0 || limits.app_ids.limit == 0 ? .green : .orange
                    )
                }
                if let err = limits.error, !err.isEmpty {
                    Text(tr(err)).font(.system(size: 11.5)).foregroundStyle(.orange)
                }
            } else {
                Text(tr(client.status?.login_needed == true ? "Войди в Apple ID, чтобы увидеть лимиты" : (client.busy ? "Считаем лимиты Apple ID…" : "Лимиты пока недоступны. Нажми ↻")))
                    .font(.system(size: 12)).foregroundStyle(.secondary)
            }
        }
    }

    private func limitCard(title: String, symbol: String, explanation: String, active: Int, total: Int, subtitle: String, color: Color) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 5) {
                Image(systemName: symbol).font(.system(size: 12, weight: .medium)).foregroundStyle(.secondary)
                Text(tr(title)).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.secondary)
                Spacer(minLength: 0)
                ExplanationBadge(title: title, explanation: explanation)
            }
            HStack(alignment: .firstTextBaseline, spacing: 2) {
                Text("\(active)").font(.system(size: 23, weight: .semibold, design: .rounded)).foregroundStyle(.primary).monospacedDigit()
                if total > 0 { Text("/ \(total)").font(.system(size: 14, weight: .medium)).foregroundStyle(.secondary).monospacedDigit() }
                Spacer(minLength: 0)
            }
            if total > 0 {
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule().fill(Color.primary.opacity(0.08))
                        Capsule().fill(color).frame(width: geo.size.width * min(1, max(0, Double(active) / Double(total))))
                    }
                }.frame(height: 3).accessibilityHidden(true)
            } else { Color.clear.frame(height: 3) }
            Text(subtitle).font(.system(size: 10.5)).foregroundStyle(.secondary).lineLimit(2).frame(minHeight: 24, alignment: .topLeading)
        }
        .padding(10)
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
            rows.append("\(item.name)\(item.device_class.isEmpty ? "" : " (\(item.device_class))")\(item.expires_text.isEmpty ? "" : " — " + String.localizedStringWithFormat(tr("до %@"), item.expires_text))")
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
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(tr("Аккаунты")).font(.system(size: 13, weight: .semibold)).foregroundStyle(.primary)
                Spacer()
                if let status = client.status, !status.accounts.isEmpty {
                    Button { client.openLoginInTerminal() } label: {
                        Label(tr("Добавить Apple ID"), systemImage: "plus")
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .help(tr("Добавить Apple ID"))
                }
            }
            if let status = client.status {
                if status.accounts.isEmpty {
                    Button(tr("Войти по Apple ID")) { client.openLoginInTerminal() }
                        .buttonStyle(.bordered)
                } else {
                    VStack(spacing: 0) {
                        ForEach(status.accounts) { account in
                            Button {
                                client.switchAccount(account.email)
                            } label: {
                                HStack(spacing: 10) {
                                    Image(systemName: account.selected ? "checkmark.circle.fill" : "circle")
                                        .foregroundStyle(account.selected ? Color.accentColor : Color.secondary)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(account.email).font(.system(size: 12.5, weight: account.selected ? .semibold : .regular)).lineLimit(1)
                                        if !account.team.isEmpty {
                                            Text(account.team).font(.system(size: 10.5, design: .monospaced)).foregroundStyle(.secondary).lineLimit(1)
                                        }
                                    }
                                    Spacer(minLength: 0)
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(account.selected ? Color.accentColor.opacity(0.07) : Color.clear)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .disabled(client.busy)
                            if account.id != status.accounts.last?.id { Divider().padding(.horizontal, 10) }
                        }
                    }.clipShape(RoundedRectangle(cornerRadius: 10)).modifier(Surface())
                }
            } else {
                ProgressView().controlSize(.small)
            }
        }
    }

    private var appsSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(tr("Приложения")).font(.system(size: 13, weight: .semibold)).foregroundStyle(.primary)
                Spacer()
                Button { client.revealQueue() } label: { Image(systemName: "folder") }
                    .buttonStyle(.borderless).help(tr("Открыть папку IPA"))
                Button { chooseIPA() } label: {
                    Label(tr("Добавить IPA"), systemImage: "plus")
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .help(tr("Добавить IPA"))
                .disabled(client.busy)
            }
            if let status = client.status {
                if status.apps.isEmpty {
                    Button { chooseIPA() } label: {
                        VStack(spacing: 6) {
                            Image(systemName: "arrow.down.doc").font(.system(size: 22)).foregroundStyle(.secondary)
                            Text(tr("Перетащи IPA сюда или выбери файл")).font(.system(size: 12))
                        }.frame(maxWidth: .infinity).padding(.vertical, 16)
                            .overlay { RoundedRectangle(cornerRadius: 9).strokeBorder(Color.primary.opacity(0.16), style: StrokeStyle(lineWidth: 1, dash: [4, 4])) }
                    }.buttonStyle(.plain).disabled(client.busy)
                } else {
                    LazyVStack(spacing: 0) {
                        ForEach(status.apps) { app in
                            appRow(app)
                            if app.id != status.apps.last?.id { Divider().padding(.horizontal, 10) }
                        }
                    }.clipShape(RoundedRectangle(cornerRadius: 10)).modifier(Surface())
                }
                HStack(spacing: 10) {
                    if !status.devices.isEmpty {
                        Picker(tr("Устройство"), selection: $client.selectedDevice) {
                            Text(tr("Выбери iPhone")).tag(String?.none)
                            ForEach(status.devices) { device in
                                let code = status.mi_id?.target(for: device.udid).map { " · \($0)" } ?? ""
                                Text(device.name + code + (device.online ? "" : " (" + tr("не на связи") + ")")).tag(Optional(device.udid))
                            }
                        }.pickerStyle(.menu).labelsHidden().frame(maxWidth: 190).disabled(client.busy)
                    }
                    Spacer()
                    Button {
                        client.installSelected()
                    } label: {
                        Label(String.localizedStringWithFormat(tr("Установить (%lld)"), Int64(client.selected.count)), systemImage: "arrow.down.circle.fill")
                    }
                    .buttonStyle(.borderedProminent).controlSize(.small)
                    .disabled(client.selected.isEmpty || client.busy || (status.devices.count > 1 && client.selectedDevice == nil))
                }
                .padding(.top, 2)
                if let device = status.devices.first(where: { $0.udid == client.selectedDevice }), let check = device.preflight {
                    readiness(device, check)
                } else if status.devices.isEmpty {
                    Label(tr("Подключи iPhone по USB"), systemImage: "cable.connector").font(.caption)
                }
            }
        }
        .dropDestination(for: URL.self) { urls, _ in
            let files = urls.filter { $0.isFileURL && $0.pathExtension.lowercased() == "ipa" }
            guard !client.busy, !files.isEmpty else { return false }
            client.addIPAs(files.map(\.path))
            return true
        }
    }

    private func readiness(_ device: MiLoadlyDevice, _ check: MiLoadlyPreflight) -> some View {
        let messages = [
            "connect": "Подключи iPhone по USB",
            "trust": "Разблокируй iPhone и нажми «Доверять»",
            "developer": "Включи режим разработчика в настройках iPhone",
            "login": "Добавь Apple ID для подписи",
            "refresh": "Обнови лимиты Apple",
            "ids": "Нет новых App ID. Дождись сброса лимита",
            "capacity": "Освободи место или выбери меньше новых приложений"
        ]
        let installed = Set(device.apps.map(\.bundle_id))
        let need = client.selected.subtracting(installed).count
        let capacity = check.slots.map { need > $0 } ?? false
        let hints = check.hints + (capacity ? ["capacity"] : [])
        return VStack(alignment: .leading, spacing: 5) {
            HStack {
                if check.trusted {
                    Label(tr("Доступ подтверждён"), systemImage: "checkmark.circle.fill").foregroundStyle(.green)
                }
                Spacer()
                Button(tr("Проверить заново")) { client.load(refreshLimits: true) }
                    .controlSize(.small).disabled(client.busy)
            }
            if check.free {
                Text([check.slots.map { tr("Мест") + " " + String($0) },
                      check.ids.map { "App ID " + String($0) },
                      tr("Подпись до 7 дней")].compactMap { $0 }.joined(separator: " · "))
                    .foregroundStyle(.secondary)
            }
            ForEach(hints, id: \.self) { key in
                if let message = messages[key] {
                    Label(tr(message), systemImage: "exclamationmark.triangle").foregroundStyle(.orange)
                }
            }
        }.font(.caption).padding(10).modifier(Surface())
    }

    private func appRow(_ app: MiLoadlyWatchedApp) -> some View {
        HStack(spacing: 9) {
            Toggle("", isOn: Binding(
                get: { client.selected.contains(app.bundle_id) },
                set: { on in
                    if on { client.selected.insert(app.bundle_id) } else { client.selected.remove(app.bundle_id) }
                }))
                .labelsHidden()
                .toggleStyle(.checkbox)
                .disabled(client.busy)
            AppIconView(path: app.icon, name: app.name, size: 29)
            VStack(alignment: .leading, spacing: 2) {
                Text(app.name).font(.system(size: 12.5, weight: .semibold)).lineLimit(1).help(app.bundle_id)
                Text("\(app.version) (\(app.build))").font(.system(size: 10.5)).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            HStack(spacing: 8) {
                if let pending = app.pending {
                    switch pending.status {
                    case "waiting": statusPill("ждёт", color: .orange)
                    case "approved": statusPill("подтверждено", color: .accentColor)
                    case "dismissed": statusPill("отложено", color: .secondary)
                    default: EmptyView()
                    }
                }
                if let summary = installedSummary(app) {
                    Text(summary.text).font(.system(size: 11, weight: .semibold)).foregroundStyle(daysColor(summary.days)).monospacedDigit()
                }
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(client.selected.contains(app.bundle_id) ? Color.accentColor.opacity(0.045) : Color.clear)
        .contextMenu {
            if app.pending != nil {
                Button(tr("Отложить обновление")) { client.dismiss(app.bundle_id) }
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
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(tr("Устройства")).font(.system(size: 13, weight: .semibold)).foregroundStyle(.primary)
                Spacer()
                if hasInstalledApps {
                    Button {
                        client.renewNow()
                    } label: {
                        Label(tr("Продлить сейчас"), systemImage: "arrow.triangle.2.circlepath")
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(client.busy)
                }
            }
            if let status = client.status {
                if status.devices.isEmpty {
                    Text(tr("Нет устройств")).font(.system(size: 12)).foregroundStyle(.secondary)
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
                ZStack {
                    RoundedRectangle(cornerRadius: 7).fill(device.online ? Color.accentColor.opacity(0.12) : Color.primary.opacity(0.06))
                    Image(systemName: device.online && device.transport.hasPrefix("wifi") ? "wifi" : "iphone")
                        .font(.system(size: 13, weight: .medium)).foregroundStyle(device.online ? Color.accentColor : Color.secondary)
                }.frame(width: 30, height: 30)
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 5) {
                        Text(device.name).font(.system(size: 12.5, weight: .semibold)).lineLimit(1)
                        if let code = client.status?.mi_id?.target(for: device.udid) {
                            Text(code)
                                .font(.system(size: 10, weight: .medium, design: .monospaced))
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 5).padding(.vertical, 2)
                                .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 4))
                                .help(tr("Код подтверждения для ручных запросов iOS"))
                                .textSelection(.enabled)
                        }
                    }
                    if !device.online { Text(tr("Не на связи")).font(.system(size: 10.5)).foregroundStyle(.secondary) }
                    else if device.verified == false { Text(tr("Последние известные данные")).font(.system(size: 10.5)).foregroundStyle(.orange).lineLimit(1) }
                    else {
                        let details = [device.transport.hasPrefix("wifi") ? "Wi-Fi" : "USB", device.model ?? "", device.system ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
                        Text(details).font(.system(size: 10.5)).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                Spacer(minLength: 0)
                if device.developer_mode == false && device.online { Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange).help(tr("На iPhone выключен режим разработчика")) }
                if let count = device.sideloaded_count {
                    Text(limitValue(count, device.sideloaded_limit ?? 0))
                        .font(.system(size: 11, weight: .semibold)).monospacedDigit()
                        .foregroundStyle(device.sideloaded_limit == 3 && count >= 3 ? Color.orange : Color.secondary)
                        .help(tr("Установленные приложения"))
                }
            }
            if !device.apps.isEmpty {
                Divider()
                Label(tr("Календарь продлений"), systemImage: "calendar").font(.caption.bold())
                let due = device.apps.filter { $0.renew_soon == true }
                if device.online, device.verified == true, !due.isEmpty {
                    Button(tr("Продлить истекающие за 3 дня") + " (\(due.count))") { client.renewSoon(device) }
                        .controlSize(.small).disabled(client.busy || client.status?.login_needed == true)
                }
            }
            if device.apps.isEmpty {
                Text(tr(device.online ? "Нет sideload-приложений" : "Приложения появятся при подключении"))
                    .font(.system(size: 11.5)).foregroundStyle(.secondary)
                    .padding(.leading, 24)
            }
            ForEach(device.apps) { app in
                HStack(spacing: 8) {
                    AppIconView(path: app.icon, name: app.name, size: 24)
                    Text(app.name).font(.system(size: 12)).lineLimit(1)
                    Text(app.version).font(.system(size: 11.5)).foregroundStyle(.secondary)
                    if app.managed == false {
                        Text(tr("с телефона")).font(.system(size: 10.5)).foregroundStyle(.secondary)
                    }
                    Spacer()
                    VStack(alignment: .trailing, spacing: 1) {
                        if let exp = app.profile_expiry, exp > 0 {
                            Text(Date(timeIntervalSince1970: exp), format: .dateTime.day().month(.abbreviated).hour().minute())
                                .font(.caption.monospacedDigit())
                        }
                        Text(app.days_left == nil ? "—" : expiryText(app.days_left))
                            .font(.caption2).foregroundStyle(deviceDaysColor(app))
                    }
                }
                .help(appHelp(app))
                .padding(.leading, 4)
            }
        }
        .padding(9)
        .modifier(Surface())
    }

    private func statusPill(_ title: String, color: Color) -> some View {
        Text(tr(title)).font(.system(size: 10.5, weight: .medium))
            .foregroundStyle(color).padding(.horizontal, 7).padding(.vertical, 3)
            .background(color.opacity(0.12), in: Capsule())
            .lineLimit(1)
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
            lines.append(String.localizedStringWithFormat(tr("Ошибка: %@"), tr(app.last_error)))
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
