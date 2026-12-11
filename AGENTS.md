# VoiceSpace для macOS: заметки для агента

Эта рабочая копия — перенос VoiceSpacePC на macOS. Актуальные команды и ручная приёмка — в `README.md`.
`npm run build:mac` создаёт `.app` и `.dmg`; обычный `tauri build` — только `.app`. Windows NSIS вынесен в `src-tauri/tauri.windows.conf.json`.
На macOS сессия хранится в Keychain (`protect.rs`), privacy API — в `platform.rs`, описания микрофона и entitlements — в plist рядом с Cargo.toml.
Не меняйте веса, SHA-256 и алгоритмы распознавания ради переноса платформы. Ниже сохранены исходные заметки Windows/Android; Windows-пути и DPAPI относятся только к Windows.

# Исходные заметки VoiceSpace для Windows

Этот репозиторий — приложение для ПК (Tauri 2: ядро на Rust, интерфейс на React + TypeScript). Android-проект,
сервер и замеры лежат отдельно в `F:\Project\VoiceSpace`; его заметки сохранены ниже без изменений.

## Что где лежит

| Путь | Что это |
|---|---|
| `src-tauri/engine/` | Движок без Tauri: порт `GigaAmFrontend`, `GigaAmRecognizer` (только greedy RNNT), `AsrBoundary`, `NemotronFrontend`, `NemotronDiarizer`, `SpeakerAlignment`, `LiveTranscriber`; плюс декодирование файлов (Symphonia) и ресемплер |
| `src-tauri/src/` | Приложение: `session.rs` (запись, диктовка, импорт), `recorder.rs` (cpal), `models.rs` (загрузка, SHA-256, импорт из папки), `store.rs` (записи), `auth.rs` (вход), `lib.rs` (команды, настройки, горячая клавиша) |
| `src/` | Интерфейс: `App.tsx` (вход, каркас, главная, оверлей), `pages.tsx` (остальные экраны), `state.tsx` (состояние и события), `i18n.ts` (ru/en), `theme.ts` (палитра из `AppTheme.java`) |
| `build-models/` | Не в git: жёсткие ссылки на модели для примеров движка |

## Команды

```bash
npm install
npx tauri dev                      # приложение с перезагрузкой
npm run build                      # проверка типов и сборка интерфейса
npx tauri build                    # установщик: src-tauri/target/release/bundle/nsis/
cd src-tauri && cargo run --release -p voicespace-engine --example transcribe -- ../build-models <аудио> [--speakers]
cd src-tauri && cargo run --release -p voicespace-engine --example live -- ../build-models <аудио> [секунд] [скорость]
```

Интерфейсом в dev-режиме можно управлять без мыши: запустить `npx tauri dev` с переменной
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`, затем
`node tools/cdp.mjs shot.png "<js>"` (команды Tauri доступны как `window.__TAURI_INTERNALS__.invoke`).

## Что важно знать

- Движок сверен с Java-версией на `tests/evaluation/cache/899.mp3` (8,7 мин, 1368 слов): признаки обеих моделей
  совпадают бит в бит, слова, времена и спикеры совпадают полностью при одинаковой версии ONNX Runtime (1.31).
  С ORT 1.24 из Android-замеров расходятся 79 слов из 1368 — это разница версий ORT, а не порта.
  Меняя движок, повторяйте такую сверку.
- `ort` закреплён на `=2.0.0-rc.15` (ONNX Runtime 1.31, статическая линковка). Программе нужны системные
  `DirectML.dll` и VC++ Redistributable; запуск без них на чистой Windows не проверялся.
- Фон экрана регистрации (`Wave` в `App.tsx`) повторяет `ConceptBackgroundView`: та же картинка, сетка 24×8, период 16 с.
- Режимы: «Диктовка» (текст без спикеров, глобальная клавиша), «Live-чат» (спикеры только при включённом
  переключателе), «Импорт» (файлы до 3 часов).
- Диктовка по горячей клавише печатает текст в активное окно по мере распознавания (`type_text`, Unicode-ввод,
  буфер обмена не трогается). Для неё пауза ищется после 2 с звука, а не 4 с (`DICTATION_WINDOW`): на первых
  2 минутах `899.mp3` расхождение живого текста с офлайн-расшифровкой — 42 слова из 279 при 4 с, 48 при 3 с,
  54 при 2 с. Если текст не печатался по ходу (своё окно в фокусе или вставка выключена), короткая диктовка
  после остановки распознаётся ещё раз целиком и попадает в буфер обмена.
- Аватар скачивает само приложение (`auth::avatar`, как `AccountAvatarView` на Android) и отдаёт интерфейсу data-URL;
  прямая загрузка в WebView — запасной путь. Чем кончилась загрузка, видно в атрибуте `data-source` у `.avatar`.
- Распознаватель один на процесс (`AppState.recognizer`), задачи идут по очереди.
- Данные: `%APPDATA%\com.voicespace.desktop` — `models/`, `recordings/<sha256 владельца>/`, `settings.json`,
  `session.bin` (токен сессии, зашифрован DPAPI). Без входа приложение недоступно: интерфейс показывает только
  экран регистрации, а команды записи и хранилища возвращают `unauthorized`.
- Строки интерфейса добавляйте в оба языка в `src/i18n.ts`; цвета берите из CSS-переменных (`--accent`, `--surface`…).
- Хэши моделей в `models.rs` должны совпадать с `SpeechModels.java`.

## Не проверено

- Скачивание моделей с сервера целиком (проверены импорт из папки и ответ зеркала на Range-запрос).
- Печать текста в чужое окно по горячей клавише и перетаскивание файлов мышью.
- Шрифт Matter: лицензия на распространение не подтверждена (см. `design/FONTS.md` в Android-проекте).

---

# VoiceSpace: заметки для агента

VoiceSpace записывает разговоры и расшифровывает русскую речь на устройстве: GigaAM v3 (RNNT, ONNX) даёт текст,
Nemotron-3-Diarization (ONNX) размечает спикеров. Android-приложение готово в версии 1.2; следующий этап —
приложение для Windows.

## Что где лежит

| Путь | Что это |
|---|---|
| `app/` | Android-приложение: Java, без Kotlin и без XML-разметки, пакет `com.voicespace.app`, minSdk 26 |
| `server/` | Сервер авторизации (Node.js 24+, SQLite, `jose`): вход через Google и Telegram |
| `bot/` | Telegram-бот: текст от Groq `whisper-large-v3-turbo`, спикеры локально через Nemotron |
| `tests/` | Замеры качества и скорости распознавания, у каждой папки свой README с выводами |
| `design/` | Шрифты и референсы |
| `build/` | Не в git: модели, кэши, APK, рабочие файлы замеров |

## Команды

Оболочка — Git Bash на Windows. `rg` не установлен, используйте `grep` и `find`.

```bash
./gradlew.bat assembleDebug          # APK: app/build/outputs/apk/debug/app-debug.apk
./gradlew.bat testDebugUnitTest      # JVM unit-тесты
python -m unittest bot/test_speakers.py
```

Нужны JDK 17, Android SDK 36, `sdk.dir` в `local.properties` и `auth.properties` (образец —
`auth.properties.example`). Оба файла не в git.

Эмулятор и установка:

```bash
E:/AndroidStudio/Sdk/emulator/emulator.exe -avd Medium_Phone -no-snapshot-load
adb -s emulator-5554 install -r app/build/outputs/apk/debug/app-debug.apk
adb -s emulator-5554 shell am start -n com.voicespace.app/.MainActivity
```

- Запускайте эмулятор с `-no-snapshot-load`: при загрузке из снапшота экран зависал, хотя система работала.
- В Git Bash перед `adb shell` с путями вида `/data/...` ставьте `MSYS_NO_PATHCONV=1`.
- Данные отладочной сборки доступны через `adb shell run-as com.voicespace.app`.

## Устройство Android-приложения

- Весь рабочий интерфейс строится кодом в `RecordingsView.java` и перестраивается методом `build()`.
  Вкладки: 0 — главная, 1 — Live-чат, 2 — «Готовые», 3 — настройки. Экраны из настроек — `SettingsPages.java`,
  панель правовой информации — `LegalSheet.java`, логика списка записей — `LibraryPage.java`.
- Цвета, акцент, размер текста и анимации берутся из `AppTheme.java`. Не вписывайте цвета числами: берите
  `AppTheme.BG/SURFACE/INK/MUTED/ACCENT/...`, для текста на акценте — `AppTheme.ON`.
- Подсветка нажатия ставится на строку (`rowSurface()`), а не на карточку. `setAddStatesFromChildren` на
  контейнере не используйте: из-за него подсвечивалась вся карточка.
- Строки лежат в `res/values` (русский) и `res/values-en`: `workspace_strings`, `operation_strings`,
  `settings_strings`, `library_strings`. Каждую новую строку добавляйте в оба языка.
- `RecordingsActivity.java` управляет записью, импортом, воспроизведением и обработкой. Записи хранит
  `RecordingStore.java`: JSON плюс аудио в `files/recordings/<sha256 владельца>/`.
- Стиль кода плотный, без комментариев без необходимости, без новых зависимостей.

## Распознавание

- Классы `GigaAmRecognizer`, `GigaAmFrontend`, `NemotronDiarizer`, `NemotronFrontend`, `SpeakerAlignment`,
  `AsrBoundary`, `PcmChunks`, `LiveTranscriber`, `RecordedSpeakers` не зависят от Android и работают на обычной
  JVM с ONNX Runtime для десктопа. Так устроены все замеры в `tests/` и определение спикеров в боте.
- От Android зависят `AudioDecoder` (MediaCodec), `PcmRecorder` (AudioRecord), `TranscriptionPipeline`,
  `RecordingStore`, `SpeechModels`, `AuthClient`, `AuthController`.
- Файлы моделей и их SHA-256 закреплены в `SpeechModels.java`. Смена весов требует размещения новых файлов на
  сервере и новых хэшей.
- Локальные копии: `build/research/models` (GigaAM), `build/nemotron` (Nemotron),
  `build/research/onnxruntime-desktop-1.24.3.jar` (совпадает с `onnxruntime-1.24.3.jar` из Maven Central).

Замеры и их выводы:

| Папка | Что измерено |
|---|---|
| `tests/evaluation` | Базовое качество (WER) и ошибка разметки спикеров на десктопе |
| `tests/decode-study` | Правка декодера в 1.2: 1580 → 1414 ошибок в словах на шести отложенных монтажах; на сверке по субтитрам на 11 ошибок хуже |
| `tests/android-speed` | Потоки кодировщика: −26% времени на эмуляторе с 6 ядрами, без изменений на 4; на ARM не проверено |
| `tests/diar-speed` | Разметка спикеров: 96–98% времени — сама нейросеть, заметного ускорения нет |
| `tests/pipeline-speed` | Не закончено: правки декодирования аудио вошли в 1.2 без проверки на устройстве |

Прежде чем менять распознавание, прочитайте README в `tests/`: многие идеи уже проверены и отклонены.
Сравнивайте «до» и «после» парными прогонами и держите отдельный набор данных, который не участвовал в подборе.

## Для приложения на Windows

- Движок распознавания можно взять как есть: классы из списка выше плюс `ai.onnxruntime` для десктопа. Пример
  сборки и запуска без Android — `tests/decode-study/run.py`, `tests/diar-speed/run.py`, `bot/setup.py`,
  `bot/diarizer/DiarCli.java`.
- Заново понадобятся: захват звука с микрофона, декодирование импортируемых файлов (в боте это делает ffmpeg:
  16 кГц, моно, PCM16), хранилище записей, загрузка моделей с проверкой хэшей, интерфейс.
- Формат, который ждут движки: 16 кГц, моно, PCM16 little-endian.
- Вход: приложение создаёт verifier, шлёт S256 challenge на `POST /auth/start`, открывает ссылку в системном
  браузере и опрашивает `POST /auth/exchange`. Подробности — `server/README.md`. Сервер авторизации —
  `https://voice.uneed.bond`.
- Замеры скорости на десктопе уже есть в таблице выше; на Windows кодировщик тоже будет основным расходом.

## Бот и сервер

- Бот: `bot/bot.py`, склейка текста со спикерами — `bot/speakers.py`. Подготовка окружения:
  `pip install -r bot/requirements.txt`, затем `python bot/setup.py` (нужен JDK 17+). Токены — в `bot/.env`
  (`TELEGRAM_BOT_TOKEN`, `GROQ_API_KEY`), образец — `bot/.env.example`.
- На сервере бот стоит в `/opt/voicespace-bot`, служба `voicespace-bot.service`, токены в
  `/opt/voicespace-bot/.env`. Сервер авторизации — `/opt/voicespace-auth`, служба `voicespace-auth.service`.
  Обе работают от пользователя `voicespace`. На том же сервере работают другие проекты: не трогайте ничего
  вне этих папок и служб.
- Развёртывание сервера авторизации описано в `server/deploy/README.md`.

## Git и релизы

- Рабочая ветка — `feature/live-speech-evaluation`, основная — `main`. Репозиторий приватный:
  `github.com/redjex/VoiceSpace`.
- Версия 1.2 — коммит `6abbb72`, релиз `v1.2` с приложенным APK (отладочная подпись; релизной подписи в проекте
  нет). APK в репозиторий не коммитятся, они идут файлами к релизу.
- В рабочей папке лежат незакоммиченные изменения владельца, сделанные до версии 1.2: удалённые `design/*` и
  старые тесты, правки `server/`, `tests/beam-android`, `README.md`, блок Whisper Turbo в `app/build.gradle`,
  папки `tests/whisper-turbo` и `tests/zip-parity`. Не откатывайте и не коммитьте их без прямой просьбы.
- Папка `bot/` и этот файл пока не закоммичены.
- Перед коммитом проверяйте, что в него не попали `.env`, `auth.properties`, `local.properties`, ключи и APK.

## Открытые вопросы

- Правка точности декодера: оставить или откатить (см. `tests/decode-study/README.md`).
- Правило потоков кодировщика не проверено на ARM-телефоне; возврат к двум потокам — одна строка в
  `GigaAmRecognizer.encoderThreads()`.
- Правки декодирования аудио (`AudioDecoder`, `PcmChunks`, `TranscriptionPipeline`) не доведены: импорт файлов
  на устройстве с ними не проверялся.
- Текст в «Правовой информации» составлен по коду и не проверен юристом; политики конфиденциальности и
  пользовательского соглашения нет.
- Бот: путь от сообщения в Telegram до ответа через Groq ни разу не проверен целиком.
- Список значков в `app/src/main/assets/licenses/lucide.txt` не дополнен новыми иконками.
