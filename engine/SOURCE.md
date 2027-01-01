# Движок MiLoadly

Подпись, вход по Apple ID, установка и диагностика устройств собраны из открытого проекта
**Sidelight 1.6.0** (GPL-3.0-only): https://github.com/second-light/Sidelight
Зафиксированный коммит: `474d5f108db6238b7454dff448581cd8aeae5883` (2026-12-31), с локальными правками MiLoadly:
- вход и провижининг нового Mac используют серийный номер `C02000010000` вместо отклонённого Apple 1 января 2027
  (`C02000000000` даёт `-20970` на первом шаге входа) — `3rdparty/omnisette/src/{lib.rs,remote_anisette_v3.rs}`,
  `docs/apple-changes.md`;
- имя сертификата по `SIDELIGHT_MACHINE_NAME` и поиск существующего сертификата по ключу, чтобы второй Mac не отзывал
  сертификат первого (`apps/sidelight-cli/src/commands/sign.rs`, `crates/sidelight_core/src/utils/certificate.rs`);
- добавлен маленький helper `engine/source/apps/miloadly-probe` для списка подключённых iPhone и версий установленных
  приложений через тот же стек `idevice`/`usbmuxd`.

Полные исходники лежат в `engine/source` (включая `LICENSE` и `THIRD_PARTY_LICENSES.txt`).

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
