# ru-linux/builder

Rust-ядро сборочного комбайна ru-linux: TOML-рецепты → DAG → закреплённые
исходники → namespace/chroot → `.apk` v3 → `Packages.adb`.
Отдельная команда собирает персональное LLVM-ядро и безопасно публикует запись Limine.

Контекстные документы `01-project-overview.md` … `05-roadmap.md` в этом
checkout находятся **в корне**, а не в `AI/`. Исходные документы не изменены.
Подробный отчёт о реализации и границах проверки: [docs/stage-2-report.md](docs/stage-2-report.md).

## Требования

- Linux x86_64 с user, mount, PID, UTS, IPC и network namespaces, разрешёнными
  для пользователя сборки; `unshare`, `mount`, `chroot`, `flock`, POSIX `/bin/sh`.
- Rust ≥ 1.74 (проверено с 1.88.0), Git, curl с TLS и OpenSSL CLI для SHA-256.
- **Настоящий `ru-linux/apk-tools` v3** с `mkpkg`, `mkndx`, `verify` и zstd.
  Проверен форк версии 3.0.8, commit `84f46aecf4100b943c55eeab327da9ba28aff1d1`.
  APKv2-only утилита здесь не подходит.
- Отдельный заранее подготовленный bootstrap rootfs с целевым компилятором,
  заголовками, линкером, libc и установленными bootstrap-пакетами в базе apk.
  Builder не скачивает bootstrap ОС автоматически и не подмешивает host-библиотеки.
- В rootfs нужны `/bin/sh` и каталоги `/build`, `/files`, `/patches`, `/tmp`, `/proc`,
  `/dev`; для `/dev/{null,zero,random,urandom}` достаточно обычных пустых файлов:
  на время сборки они заменяются отдельными bind mounts устройств.
  Шаблон должен быть распакованным деревом без смонтированных `/proc`/`/sys`,
  сокетов и FIFO. Не включайте туда секреты. Для rootless-копирования используйте
  обычные файлы-заглушки в `/dev`, а не device nodes.

Rust-зависимости закреплены `Cargo.lock` на GitHub-коммитах; это также позволяет
собрать проект в окружении с доступом к GitHub, но без доступа к crates.io.
Ни toolchain, ни rootfs, ни загруженные исходники не включаются в Git.

## Запуск

```sh
cargo build --release --locked
cp builder.example.toml builder.toml
# Отредактировать пути; подготовить recipes/ и rootfs/.
./target/release/ru-linux-builder validate
./target/release/ru-linux-builder build mimalloc
./target/release/ru-linux-builder build linux --variant generic
./target/release/ru-linux-builder build mimalloc --force
./target/release/ru-linux-builder clean
```

Глобальные CLI-флаги `--config`, `--recipes`, `--cache`, `--work`, `--output`,
`--rootfs`, `--apk`, `--jobs` переопределяют `builder.toml`. `jobs` по умолчанию —
число доступных CPU. Относительные пути конфигурации разрешаются от **текущего
рабочего каталога**, не от расположения TOML. Неизвестные ключи, неверные типы,
пересекающиеся storage roots, `/` и корень текущего проекта в качестве storage
отклоняются. `clean` очищает только рабочее дерево с маркером владения builder;
кэш и выходной репозиторий сохраняются.

`validate` проверяет схемы, профили, наследование, shell-синтаксис всех фаз,
провайдеров и циклы. Внешние bootstrap-зависимости выводятся отдельно. Отсутствие
их рецептов не означает, что они доступны: `build` требует удовлетворить все
зависимости из bootstrap-базы apk и собранных локальных артефактов, без сети.
Сборка нескольких конфликтующих вариантов одного пакета в одном DAG отклоняется
явной ошибкой; выбрать один вариант через зависимость/подпакет можно.

## Контракт ru-linux/recipes

- Каталоги `base|core|desktop/<package>/recipe.toml`, `profiles/*.toml`,
  `patches/<package>/*.patch`; локальные файлы рецепта доступны через `$FILES`.
- Источники: `source.git` только `https://github.com/ru-linux/<fork>` с обязательным
  полным 40-hex `commit`, либо HTTPS `url` с обязательным 64-hex `sha256`.
  Ветки — только метаданные; сборка никогда не использует плавающий HEAD.
  Submodules автоматически не инициализируются.
- HTTPS-only curl, в том числе redirects; SHA-256 проверяется при загрузке **и**
  повторном использовании кэша. HTTP-зеркала из старых рецептов принимаются как
  метаданные, но игнорируются при скачивании; HTTPS primary обязателен.
- `profile.inherits`: рекурсивное слияние таблиц, полная замена массивов/скаляров.
  Флаги объединяются в порядке `profile.flag_order`; `build.flags_disable`
  исключает группы, `build.flags.<group>` заменяет группу полностью.
  Отсутствующий `cxxflags` копируется из `cflags` этой группы. GNU toolchain не
  допускает оставшийся `-flto=thin`.
- `cmake`, `meson`, `make`, `cargo`, `custom` и `autotools` — последний нужен
  реальным рецептам glibc и Limine. Общая фаза рецепта заменяет default driver;
  фаза выбранного варианта добавляется после общей/default фазы.
- `provides`, подпакеты и `package_suffix` вариантов участвуют в DAG как aliases.
  Зависимости `build` + `runtime` сортируются до начала компиляции. Подпакеты
  выбирают **буквальные относительные пути**, не shell glob; учитывается их `variant`.
- Экспортируются инструменты LLVM/GNU, C/C++/Rust/linker flags, пути профиля,
  `$BUILDDIR=/build/out`, `$DESTDIR=/build/dest`, `$JOBS`, `$FILES=/files`,
  `$PATCHES=/patches`, `$KMAKEFLAGS`, `$KCFLAGS`, `$KCONFIG_FRAGMENT`,
  `$KCONFIG_KEEP`, `$KERNEL_LOCALVERSION`. `KCONFIG_FRAGMENT` — список
  `SYMBOL=value`, не путь к файлу.
- Все фазы исполняются через `/bin/sh -eu`. Shell-state сохраняется внутри фазы,
  не между фазами. Патчи применяются по лексикографическому порядку: сначала
  `/patches/*.patch`, затем `/files/*.patch`, с `-p1`.
- Тарбол должен иметь один внешний каталог; распаковка со снятием одного уровня
  и без восстановления UID выполняется **внутри** песочницы. Поддержка конкретного
  формата сжатия входного tar зависит от tar/декомпрессоров bootstrap rootfs;
  создаваемые пакеты и индекс всегда используют zstd.
- Cargo driver работает `--frozen --offline`; зависимости Cargo нужно заранее
  vendor-ить/подготовить в исходниках. Скрытое скачивание из build запрещено.
  Явный `prepare_network=true` разрешает сеть только фазе prepare (например,
  `Limine ./bootstrap`); эта фаза по определению не полностью герметична.

Проверен checkout `ru-linux/recipes` на
`a5b13fd44066cdf95cf9c1c58738169400576831`: **10 рецептов и 2 профиля**.
Это совместимость текущего контракта, а не обещание поддержки будущей схемы.

## Изоляция, кэш и публикация

Каждому пакету копируется отдельный rootfs. Объявленные зависимости устанавливает
настоящий apk в user namespace с `--no-network --no-scripts`; затем rootfs
монтируется read-only. Записывать можно в build staging и tmpfs. Host include/lib
не монтируются. Окружение хоста очищается. При отказе namespaces сборка падает:
небезопасного host fallback нет.

Это защита от загрязнения и случайной линковки, **не** sandbox для запуска
враждебных рецептов: нет seccomp, cgroup-квот, внешнего таймаута и изоляции VM.
Рецепты/патчи и bootstrap считаются доверенными; отдельная машина/VM для CI
всё равно рекомендуется. В read-only rootfs нет повседневного механизма записи,
но namespace-root не является ограниченным seccomp-пользователем.

Ключ сборки включает исполняемый builder, версию apk/идентичность ключа подписи,
рецепт и локальные файлы, патчи, разрешённый профиль, выбранный вариант,
содержимое/режимы/ссылки rootfs и транзитивные ключи зависимостей. Артефакты
перехешируются на cache hit. Успешный stamp появляется только после упаковки,
`apk verify` и обновления индекса. `--force` отменяет только build-cache hit;
проверенный source cache остаётся доступен. Изменение инструментов bootstrap
инвалидирует кэш; штатная immutable-копия rootfs не должна изменяться извне во
время запуска builder.

Формат создаёт `apk mkpkg`, индекс — `apk mkndx`, а не самописный tar encoder.
Владелец файлов пакета нормализуется в root через user namespace. Публикуется
полный `Packages.adb` по всем `.apk` в output; старый gzip `APKINDEX.tar.gz` не
создаётся. Подписывание опционально (`sign_key`); без него репозиторий unsigned,
а тесты используют `--allow-untrusted`. Для production настройте доверенный ключ
в apk. Локи сериализуют build/work/repository; файлы публикуются через fsync/rename.
Это атомарность **отдельного файла**, не транзакционный snapshot всего репозитория.
Побитная воспроизводимость и нагрузочные замеры пока не квалифицированы.

## Персональное ядро

```sh
./target/release/ru-linux-builder build-native-kernel \
  --base-config /path/to/base-x86_64.config \
  --system-root /path/to/target-system
```

`--system-root` по умолчанию `/`: публикация требует прав записи в `/boot` и
`/usr/lib/modules`. На рабочем компьютере не запускайте без проверки bootstrap,
эталонного конфига, резервного ядра и свободного места. Исходники обязаны быть
из pinned `ru-linux/linux`; используется профиль `native` и variant `native`.

Конвейер копирует базовый конфиг, применяет fragment, задаёт localversion,
делает `olddefconfig`, сохраняет конфигурацию до сокращения и снимок `/proc/modules`,
запускает `yes '' | make LLVM=1 LLVM_IAS=1 ... localmodconfig`.
Затем восстанавливает обязательные USB/UAS/HID/SCSI, ext4/btrfs/xfs/exfat/ntfs3/vfat,
NLS, overlay, zram/zstd и дополнительный keep list. Встроенные драйверы не
понижаются до модулей. После повторного `olddefconfig` потеря protected symbols
приводит к отказу, а не к публикации потенциально нерабочего ядра.
Компиляция: `-march=native -mtune=native -O3`, LLVM integrated assembler, `-j$JOBS`.

Проверяются x86 boot signatures (`HdrS`, `55 aa`) и размер нового **и резервного**
образов. Сначала публикуются модули и новый образ, затем конфиг Limine:
Native первым, `Fallback Base Kernel` вторым, исходная fallback-запись и cmdline
сохраняются, первая копия `limine.conf.bak` не перезаписывается.
Обновление сериализовано локом и проверяет конкурентное редактирование конфига.

**Ограничения безопасности:** поддержан initramfs-free base contract текущего
`ru-linux/settings`. Если fallback имеет `module_path`, публикация отклоняется:
переиспользовать base-initramfs с новым набором модулей небезопасно.
Совпадающая уже установленная native module version также отклоняется, чтобы
не перезаписать модули работающего ядра. Secure Boot/signing kernel, генератор
initramfs и проверка загрузки на реальном железе в эту реализацию не входят.

## Проверки

Unit-тесты: `cargo test --lib`. Полная проверка требует реальных инструментов и
Linux namespaces, не использует fake APK и **не пропускается молча** при их отсутствии.
Для CI используйте подготовленный bootstrap; для локального C-теста можно
собрать отдельную, **только тестовую** rootfs из уже установленных host-инструментов:

```sh
python3 tools/prepare-test-rootfs.py /absolute/path/test-rootfs \
  --clang /absolute/path/clang --lld /absolute/path/ld.lld \
  --resources /absolute/path/clang-resource-directory
# --resources содержит include/, обычно это вывод clang -print-resource-dir.
export RULINUX_TEST_ROOTFS=/absolute/path/test-rootfs
export RULINUX_TEST_APK=/absolute/path/to/apk
./tools/test.sh
```

Helper ориентирован на Linux/glibc x86_64 и требует host C development files.
Он отказывается использовать существующий каталог, не скачивает файлы и не
создаёт production rootfs. В самом тесте компилятор и libc доступны только из
копии этого дерева — host directories не bind-монтируются.

Интеграционный тест создаёт source tar локально, помещает его по проверяемому
SHA-256 в source cache, запускает настоящий CLI и проверяет сборку C, DAG и
виртуальную зависимость, read-only rootfs, подпакеты, APKv3 metadata/checksums,
установку из индекса, cache hit/invalidation/corruption, варианты и clean.
Рецепты внешних проектов не скачиваются при `cargo test`.

Проверено: `cargo build --release`, `cargo test` (**37 unit + 2 integration**,
0 ignored), rustfmt, Clippy с `-D warnings`, `sh -n`, ShellCheck.
Критерий всей стадии 2 roadmap — сборка mimalloc/chimerautils/dinit/apk-tools —
**ещё не подтверждён**: нужен production bootstrap и отдельный полный прогон.
