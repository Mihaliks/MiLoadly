# Движок MiLoadly

Подпись, вход по Apple ID, установка и диагностика устройств собраны из открытого проекта
**Sidelight 1.5.0** (GPL-3.0-only): https://github.com/second-light/Sidelight
Зафиксированный коммит: `6491302ef24ebf8db9f0d3f2d5bdda8a4a3730ec` (2026-12-27).
Полные исходники лежат в `engine/source` (включая `LICENSE` и `THIRD_PARTY_LICENSES.txt`), плюс
добавлен маленький helper `engine/source/apps/miloadly-probe` для списка подключённых iPhone и
версий установленных приложений через тот же стек `idevice`/`usbmuxd`.

Собранные локально из этих исходников бинарники:
- `engine/bin/sidelight-cli` — вход (`account login`), подпись и установка (`sign --apple-id --register-and-install`), вывод подписанного IPA;
- `engine/bin/miloadly-probe` — список телефонов и версий приложений для агента MiLoadly.

Пересборка: `scripts/build-engine.sh`.

Что важно про безопасность входа:
- пароль Apple ID вводится в `sidelight-cli account login` скрыто в терминале (`dialoguer`), не передаётся
  аргументами командной строки и не пишется в файлы; проверка идёт через SRP непосредственно с Apple по TLS;
- Anisette-данные (машина, которую эмулирует вход) Sidelight берёт с сервера SideStore (`omnisette`);
  пароль туда не передаётся;
- после входа в `~/.config/Sidelight/accounts.json` (права 0600, папка 0700) сохраняются только
  сессионные токены Apple (ADSID и Xcode GS token), сам пароль не сохраняется. `miloadly logout` их удаляет.
