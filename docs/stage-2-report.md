# Отчёт: ядро ru-linux/builder, 2026-11-30

## 1. Что сделано

Работа выполнена на `arena/6c070e9e-builder`, база
`37d3a87ec9322aae55c1fca1551884754c58da65`. Прочитаны все пять исходных
контекстных документов, расположенных в корне checkout; они не изменены.

### Структура реализации

| Файлы | Архитектура / назначение |
| --- | --- |
| `Cargo.toml`, `Cargo.lock`, `.gitignore` | Rust library + CLI; 6 закреплённых транзитивных зависимостей; release `opt-level=3`, thin LTO, 1 codegen unit, strip, abort. Кэш, target, локальные конфиги и rootfs не попадают в Git. |
| `src/main.rs`, `src/cli.rs`, `src/config.rs` | Clap-подкоманды `build`, `validate`, `build-native-kernel`, `clean`; пути/CPU budget из TOML и CLI; строгие типы и защита от пересечения storage roots. |
| `src/recipe/{mod,parser,graph}.rs` | TOML-схема фактического recipes; наследование таблиц с заменой массивов; ordered flags, overrides, disable; фазы и варианты; local/server scope; provides/подпакеты/variant aliases; итеративная DFS и цепочка цикла. |
| `src/fetcher/{mod,git,archive}.rs` | Ru-linux-only HTTPS Git + обязательный 40-hex commit, shallow fetch, detached checkout, HEAD verification; HTTPS-only архивы/redirects + mandatory SHA-256; проверка и на warm cache; межпроцессные key-locks и атомарная публикация. |
| `src/sandbox/{mod,env}.rs` | Linux user/mount/PID/UTS/IPC/net namespaces + chroot; rootfs отдельно на каждый пакет; read-only runtime/files/patches, writable staging/tmpfs; очищенное окружение и все переменные контракта; отсутствует host fallback. |
| `src/compiler/{mod,executor}.rs` | POSIX `/bin/sh -eu`, предварительный `sh -n`, фазы prepare/configure/build/check/install; cmake/meson/make/cargo/custom и autotools для glibc/Limine; экранирование options; append шагов вариантов и offline Cargo. |
| `src/packager/{mod,index}.rs` | Настоящий `apk mkpkg` → zstd APKv3, metadata/runtime depends/provides; root ownership через user namespace; безопасный split подпакетов; `apk verify`; `apk mkndx` → полный `Packages.adb`; опциональная подпись. |
| `src/kernel/{mod,hardware_scan,limine_updater}.rs` | Native pipeline из pinned ru-linux/linux; fragment + снимок модулей + LLVM localmodconfig; защита USB/HID/SCSI/ФС/NLS/zram/zstd; сохранение built-ins; olddefconfig verification; native CPU flags; проверка boot headers; staged modules/image → атомарный Limine с Native/Fallback и резервной копией. |
| `src/engine.rs`, `src/util.rs` | Полный DAG-конвейер, предварительный выбор вариантов и отказ при конфликте; apk bootstrap/local-dependency provisioning; source workers; content-addressed build stamps; проверка артефактов на cache hit; transitive invalidation; locks, streamed hashes, fsync/rename, safe clean. |
| `tests/pipeline.rs`, `tests/fixtures/**` | Реальная изолированная компиляция C с оригинальным server-v3, упаковка, индекс, установка из индекса, provides/dependencies/subpackages/variants, cache lifecycle и негативные проверки. |
| `tools/prepare-test-rootfs.py`, `tools/test.sh` | Явная подготовка test-only rootfs из установленных инструментов и воспроизводимая полная проверка без скрытых skips. |
| `README.md`, `builder.example.toml`, этот отчёт | Запуск, конфигурация, контракт, trust model, проверенные границы и незавершённая квалификация roadmap. |

### Логические коммиты

1. `1d7fbfb` — `feat(builder): initialize Rust project structure and CLI`.
2. `cbb8250` — `feat(recipe): implement TOML parser, profile inheritance and DAG resolver`.
3. `4d23e91` — `feat(fetcher): add git commit-pinned fetcher and SHA-256 archive cache`.
4. `99411e7` — `feat(sandbox): add isolated build environment and POSIX compiler drivers`.
5. `1706b6d` — `feat(packager): implement APKv3 packager and repository index generator`.
6. `f512d8d` — `feat(kernel): add native kernel protection and atomic Limine updater`.
7. `81c39e0` — `feat(builder): wire isolated DAG pipeline and content-addressed build cache`.
8. `44102db` — `style(builder): format modules and enforce warning-free Rust checks`.
9. `e983fd0` — `test(builder): add real namespace APKv3 pipeline and safety regressions`.
10. `9219114` — `test(sandbox): assert host-canary isolation and forced DAG rebuilds`.

У каждого коммита — расширенное описание архитектуры, памяти/параллелизма,
контрактов и результатов проверок на соответствующем шаге. Документация
фиксируется заключительным отдельным `docs(builder)` коммитом.

## 2. Какие оптимизации применены

- Не добавлялись async runtime, отдельный глобальный allocator, самописная
  криптография или копия APK encoder. В target ОС совместим стандартный
  allocator с глобальным mimalloc; initramfs не требует preload.
- Release profile — строго заданные настройки LLVM/Rust. К проекту не
  добавлены systemd/GRUB, устаревшие package managers и gzip-выходы.
- Source prefetch — scoped workers, максимум `min(JOBS, 8)` одновременно.
  Совместные source keys ожидают key-lock вместо повреждения кэша или ложного отказа.
- Компиляция пакетов — топологически последовательная; внутри каждого пакета
  make/ninja/cmake/cargo/Kbuild получают полный JOBS budget. Это предотвращает
  неконтролируемое умножение параллелизма и переполнение памяти ThinLTO.
- DAG — плоские индексы/векторы, по одному маркеру состояния на узел; итеративный
  обход не расходует рекурсивный стек на длинной цепочке зависимостей.
- SHA-256 — поток через OpenSSL, буфер 64 KiB; дерево хешируется без загрузки
  исходников/rootfs/архивов в память целиком и без чтения device nodes.
  В ключ входят типы, пути, режимы, данные, symlink targets и пустые каталоги.
- Кэш учитывает builder/apk/signing identity, профиль, вариант, recipe/local
  files/patches, rootfs и транзитивные зависимости. Повреждённый `.apk` не считается
  cache hit; изменение зависимости пересобирает её потребителей.
- Упаковка/индекс — нативный apk-tools со zstd:3, без Rust payload buffer.
  Файлы подпакетов перемещаются внутри staging, а не дублируются в памяти.
- Сборочный rootfs копируется, а не делит mutable host libraries. Это выбор
  надёжности и простоты проверки, **не** заявление о минимальном I/O.

**Честные границы:** io_uring не реализован; операции файловой системы и
управление процессами синхронные, source-level concurrency ограничена workers.
Параллельная сборка независимых DAG-узлов, overlay/reflink rootfs, многопоточное
сжатие одного APK, нагрузочные benchmark и побитная reproducibility не
квалифицированы. Измеренный процент ускорения/уменьшения размера не заявляется.

## 3. Результаты проверки в песочнице

### Окружение

Linux x86_64, реально работающие user/mount/PID/UTS/IPC/network namespaces.
Rust/cargo 1.88.0; Clang 23.1.5, LLD; настоящий `ru-linux/apk-tools` 3.0.8
собран из `84f46aecf4100b943c55eeab327da9ba28aff1d1`. Инструменты и их build
dependencies подготовлены в игнорируемой `.cache/`; бинарные зависимости и
сборочные артефакты не коммитились. Релизный профиль компилировался после
каждого логического этапа, тесты запускались повторно.

| Команда / проверка | Итог |
| --- | --- |
| `cargo build --release` | Успех |
| `cargo test` | Успех: **37 unit + 2 integration**, 0 failed, 0 ignored |
| `cargo test --release` | Успех: тот же полный набор в release mode |
| `cargo fmt --all -- --check` | Успех |
| `cargo clippy --all-targets --locked -- -D warnings` | Успех, предупреждений нет |
| `sh -n tools/test.sh` | Успех |
| `shellcheck -s sh tools/test.sh` | Успех, ShellCheck 0.11.0 |
| `python3 -m py_compile tools/prepare-test-rootfs.py` | Успех |
| `ru-linux-builder --recipes .cache/recipes validate` | Успех: 10 рецептов, 2 профиля, DAG без циклов; bootstrap prerequisites напечатаны отдельно |
| `git diff --check` | Успех |

Для полной проверки нужны `RULINUX_TEST_APK` и `RULINUX_TEST_ROOTFS` с абсолютными
путями; подготовка описана в README. В этой песочнице они заданы локальной
игнорируемой Cargo-конфигурацией. Отсутствие инструментов в другом окружении
даёт явную ошибку, а не успешный skip.

### Что реально сделал end-to-end тест

1. Создал C source tar, проверяемый SHA-256 source-cache entry и два рецепта:
   основной `hello` и dependency provider `support`.
2. Прочитал TOML и оригинальные server-v3/native profiles; построил DAG через
   virtual alias и подготовил отдельные rootfs.
3. Скомпилировал C посредством `/bin/sh` в namespaces/chroot с неизменёнными
   x86-64-v3, `-O3`, ThinLTO и LLD flags. Проверил переменные окружения, read-only
   rootfs, невидимость реально созданного host canary и наличие `/proc`.
4. Упаковал `support`, `hello`, `hello-doc` в реальные zstd APKv3;
   `apk verify` подтвердил integrity, `adbdump` — metadata/root ownership/provides.
5. Создал настоящий `Packages.adb`; распаковал executable и проверил
   вывод `Hello ru-linux`; установил **из индекса** `hello-virtual` + `hello-doc`,
   apk разрешил и установил также `support`.
6. Проверил cache hit, принудительную пересборку `--force`, изменение локальных файлов, транзитивное изменение
   dependency recipe, повреждение артефакта, variant `hello-test` и safe clean.

Остальные unit-тесты покрывают parser errors, inheritance cycle, flag replacement,
DAG cycle chain/self-cycle/providers, строгий Git pin/URL, corrupt SHA cache,
POSIX driver syntax/escaping, contract environment, path/symlink escapes,
protected modules, x86 image headers, Limine fallback/backup/idempotency/errors,
файловые fingerprints и private/permission-preserving atomic writes.
Диагностика `Syntax error ... expecting do` в логе — ожидаемый stderr негативного
теста shell parser; сам тест и полный прогон успешны.

### Что не проверено / не следует считать завершённым

- Не выполнена сборка полного стартового набора **mimalloc/chimerautils/dinit/apk-tools**
  через новый builder: для этого нужен production bootstrap. Поэтому **полный
  критерий готовности этапа 2 roadmap пока не подтверждён**.
- Не выполнялись реальная компиляция многогигабайтного Linux, изменение `/boot`
  текущей машины или reboot/VM boot. Kernel/Limine safety проверялись фикстурами.
- Native publication поддерживает текущий initramfs-free settings contract.
  Base entry с initramfs отклоняется до публикации, а не получает чужой initramfs.
  Установленная совпадающая module version не перезаписывается.
- Secure Boot, matching initramfs generation, VM-level hostile-code containment,
  seccomp/cgroups, сетевая квалификация всех архивных mirrors/Git-форков и
  full-system/ISO build не заявляются.
- Конфиги и образы публикуются атомарно пофайлово. Полностью транзакционного
  snapshot repository/deployment и rollback уже установленных модулей нет;
  при ошибке могут остаться неиспользуемые staged/native modules, но базовое
  fallback-ядро не перезаписывается.

## 4. Влияние на другие репозитории ru-linux

- **`ru-linux/recipes`:** проверен commit
  `a5b13fd44066cdf95cf9c1c58738169400576831`, текущая схема поддерживается без
  изменения рецептов. Нужны bootstrap-пакеты, не представленные собственными
  рецептами. HTTP mirror dash не используется; желательно заменить/удалить его
  upstream. Для Cargo нужно обеспечить vendoring/offline dependencies.
  `prepare_network=true` Limine остаётся осознанным исключением герметичности.
- **`ru-linux/apk-tools`:** нужен v3 с mkpkg/mkndx/zstd. Генерируется
  **`Packages.adb`**, не исторический gzip `APKINDEX.tar.gz`. Consumers должны
  указывать v3 repository/index и настроить доверие ключу для production.
- **`ru-linux/settings` / `ru-linux/Limine`:** текущие slash-entry Limine 12.x,
  `path: boot():/vmlinuz-ru-linux[-native]`, `default_entry:` и общая cmdline
  совместимы. Fallback сохраняется. Менять существующий initramfs-free шаблон
  для текущего режима не нужно; initramfs-based инсталляции пока отклоняются.
- **`ru-linux/linux`:** используется точный 40-hex pin рецепта, LLVM/LLVM_IAS,
  Kconfig keep/protected symbols. Если upstream изменит символ/зависимости,
  builder откажется публиковать ядро; необходимо обновить keep/base config.
- **`ru-linux/chimera-live` / установщик:** при подключении нового output требуется
  читать APKv3/ADB и заранее подготовить bootstrap; отсутствие рецептов внешних
  prerequisites не должно трактоваться как разрешение использовать host libs.

В соседние репозитории изменения не отправлялись. Коммиты созданы только в
текущей ветке builder; push/PR без отдельного запроса не выполнялись.
