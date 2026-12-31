<div align="center">
<img src="gui/Assets/AppIcon.png" width="96" alt="MiLoadly">
<h1>MiLoadly</h1>
<h3>Одна папка. Все сборки. Твой iPhone.</h3>
<p>Лёгкое open-source приложение для установки и обновления собственных iOS-приложений.</p>
<a href="https://github.com/Mihaliks/MiLoadly/releases">Скачать</a> · <a href="README.md">English</a> · <a href="https://github.com/Mihaliks">Автор</a>
<br><br>
<picture><source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/macos-ru-dark.png"><img src="docs/screenshots/macos-light.png" alt="Интерфейс с синтетическими данными" width="820"></picture>
</div>

> **Открытая бета-версия. Полноценного ручного end-to-end тестирования на Windows и macOS с физическим iPhone не было; Linux также требует проверки на реальном устройстве.** На Mac выполнены автоматические тесты, локальная сборка и синтетические UI-проверки. CI-сборка не доказывает полноценную работу Apple ID, подписи, установки и продления. Нотаризация macOS и Authenticode-подпись Windows пока отсутствуют.

## Разработка без лишних действий

**Собрал IPA → положил в единую папку → MiLoadly обнаружил сборку → тестируешь на iPhone.**

Храни версии всех своих приложений в одной конфигурируемой папке. Импортируй IPA из файлового менеджера или прямо из терминала. Агент получает статус в JSON, может положить новый билд в очередь, а MiLoadly после твоего подтверждения устанавливает его на выбранный телефон. Для уже установленного приложения можно включить автообновление новых версий; новые приложения без подтверждения не ставятся.

```bash
miloadly add ./dist/MyApp.ipa       # IDE, CI или нейросеть
miloadly status --json              # состояние для автоматизации
miloadly install --device DEVICE_UDID com.example.myapp
```

- **Все приложения в одной папке**, оригиналы проверяются по SHA-256; продление использует именно установленную версию.
- **Ясные лимиты** сертификатов, устройств и App ID, понятные подсказки, информация об аккаунтах и сроках подписи.
- **Управление устройствами** и выбор конкретного iPhone перед установкой.
- **Автопродление по твоим правилам:** автоматически, ежедневно или за 3/1 день до истечения, с опциональным временем суток.
- **Настройки** языка (русский, английский, немецкий, испанский, французский или системный) и папки IPA, без переноса или удаления старых файлов.
- **Проверенные обновления GitHub** с подтверждением конкретной версии и проверкой SHA-256 и подписи Ed25519 с версии 0.5.0-beta.6.

Ядро, планирование, обновлятор и Windows/Linux GUI — Rust. На macOS — нативный SwiftUI. Без Electron и Python-рантайма; локальный архив для Apple Silicon около 13 МБ.

<div align="center"><img src="docs/screenshots/settings.png" width="390" alt="Настройки MiLoadly"></div>

Подходящий архив ищи в [GitHub Releases](https://github.com/Mihaliks/MiLoadly/releases). Распакуй, добавь Apple ID, подключи доверенный iPhone, импортируй IPA. На Mac перенеси `.app` в «Программы», на Windows/Linux сохрани всю папку MiLoadly. Linux нужен `usbmuxd`, Windows — драйвер Apple для соединения устройства.

[Руководство для разработчиков и ИИ-агентов](docs/DEVELOPER-WORKFLOW.md) · [Сборка, приватность и ограничения](README.md) · [Сообщить о баге](https://github.com/Mihaliks/MiLoadly/issues)

Лицензия GPL-3.0-only, движок [Sidelight](https://github.com/second-light/Sidelight). Автор — [Mihaliks](https://github.com/Mihaliks).
