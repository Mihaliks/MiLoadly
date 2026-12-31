<div align="center">
<img src="gui/Assets/AppIcon.png" width="96" alt="MiLoadly">
<h1>MiLoadly</h1>
<p><b>Устанавливай свои iOS-приложения. Продлевай подпись. Знай свои лимиты.</b></p>
<a href="https://github.com/Mihaliks/MiLoadly/releases">Скачать</a> · <a href="README.md">English</a> · <a href="https://github.com/Mihaliks/MiLoadly/issues">Сообщить о баге</a>
</div>

<img src="docs/screenshots/macos-light.png" alt="Интерфейс с синтетическими данными">

**Открытая бета-версия:** Rust-ядро, нативный SwiftUI на Mac и Rust-клиент для Windows/Linux. В релизе публикуются только реально собранные артефакты. Подпись и установка через Apple ещё требуют проверки на физических устройствах; не используй бета-версию для критичных приложений.

- Очередь IPA с удобным импортом и выбором конкретного iPhone.
- Сведения об аккаунтах, сертификатах, устройствах и App ID с пояснениями.
- Автопродление подписи и отдельное автообновление уже установленных приложений. Новая установка всегда требует подтверждения.
- Удалённое с телефона приложение исчезает из списка установленных после успешной проверки; при отсутствии связи показываем последние известные данные.
- Проверка обновлений из официального GitHub-релиза при запуске. Загрузка и установка только после подтверждения.

Скачай подходящий архив из [релизов](https://github.com/Mihaliks/MiLoadly/releases), распакуй, добавь Apple ID, подключи доверенный iPhone, импортируй IPA. На Mac перенеси `.app` в «Программы», на Windows/Linux сохрани всю папку MiLoadly. Для Linux нужен `usbmuxd`, для Windows — драйвер Apple для подключения устройства. Нотаризация macOS и подпись Windows пока отсутствуют.

Подробности сборки, ограничения Apple и безопасность — в [English README](README.md), [SECURITY.md](SECURITY.md) и [engine/SOURCE.md](engine/SOURCE.md). Лицензия GPL-3.0-only, движок [Sidelight](https://github.com/second-light/Sidelight).
