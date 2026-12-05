<div align="center">

<img src="ui/src-tauri/icons/icon.png" width="128" height="128" alt="">

# Axel'

**Лаунчер Minecraft: Java Edition для тех, у кого больше одной сборки.**

Сборки не мешают друг другу, моды ставятся из Modrinth и CurseForge, а когда игра падает,
Axel' говорит, какой мод виноват, и предлагает починить. Открытый код, без рекламы и слежки.

<sub>An open-source Minecraft: Java Edition launcher for people with more than one modpack. Interface in Russian and English.</sub>

[![Версия](https://img.shields.io/github/v/release/Hewako/axel-launcher?include_prereleases&label=%D0%B2%D0%B5%D1%80%D1%81%D0%B8%D1%8F&color=53d49f)](https://github.com/Hewako/axel-launcher/releases)
[![Скачивания](https://img.shields.io/github/downloads/Hewako/axel-launcher/total?label=%D1%81%D0%BA%D0%B0%D1%87%D0%B8%D0%B2%D0%B0%D0%BD%D0%B8%D1%8F&color=53d49f)](https://github.com/Hewako/axel-launcher/releases)
[![Лицензия](https://img.shields.io/github/license/Hewako/axel-launcher?label=%D0%BB%D0%B8%D1%86%D0%B5%D0%BD%D0%B7%D0%B8%D1%8F)](LICENSE)
[![Задачи](https://img.shields.io/github/issues/Hewako/axel-launcher?label=%D0%B7%D0%B0%D0%B4%D0%B0%D1%87%D0%B8)](https://github.com/Hewako/axel-launcher/issues)

<p>
<a href="https://github.com/Hewako/axel-launcher/releases"><img alt="macOS, .dmg" src="https://img.shields.io/badge/macOS-.dmg%20%C2%B7%20%D0%BB%D1%8E%D0%B1%D0%BE%D0%B9%20Mac-000000?style=for-the-badge&logo=apple&logoColor=white"></a>
<a href="https://github.com/Hewako/axel-launcher/releases"><img alt="Windows, установщик .exe" src="https://img.shields.io/badge/Windows-.exe%20%D1%83%D1%81%D1%82%D0%B0%D0%BD%D0%BE%D0%B2%D1%89%D0%B8%D0%BA-0078D4?style=for-the-badge"></a>
<a href="https://github.com/Hewako/axel-launcher/releases"><img alt="Windows, .zip без установки" src="https://img.shields.io/badge/Windows-.zip%20%D0%B1%D0%B5%D0%B7%20%D1%83%D1%81%D1%82%D0%B0%D0%BD%D0%BE%D0%B2%D0%BA%D0%B8-1f5f99?style=for-the-badge"></a>
<a href="https://github.com/Hewako/axel-launcher/releases"><img alt="Linux, AppImage" src="https://img.shields.io/badge/Linux-AppImage-E3A008?style=for-the-badge&logo=linux&logoColor=white"></a>
<a href="https://github.com/Hewako/axel-launcher/releases"><img alt="Debian и Ubuntu, .deb" src="https://img.shields.io/badge/Debian%20%C2%B7%20Ubuntu-.deb-A81D33?style=for-the-badge&logo=debian&logoColor=white"></a>
<a href="https://github.com/Hewako/axel-launcher/releases"><img alt="Fedora, .rpm" src="https://img.shields.io/badge/Fedora-.rpm-294172?style=for-the-badge&logo=fedora&logoColor=white"></a>
</p>

<p>
  <a href="https://github.com/Hewako/axel-launcher/releases"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/download-windows-dark.png"><img alt="Скачать для Windows" src="docs/img/download-windows.png" width="240" height="56"></picture></a>
  <a href="https://github.com/Hewako/axel-launcher/releases"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/download-macos-dark.png"><img alt="Скачать для macOS" src="docs/img/download-macos.png" width="240" height="56"></picture></a>
  <a href="#установка"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/download-linux-dark.png"><img alt="Скачать для Linux: .deb, .rpm, AppImage" src="docs/img/download-linux.png" width="240" height="56"></picture></a>
</p>

[Что умеет](#что-умеет) · [Установка](#установка) · [Вопросы](#вопросы) · [Что пока не так](#что-пока-не-так) · [Помочь проекту](#помочь-проекту) · [Что нового](CHANGELOG.md)

<img src="docs/img/screenshot.png" alt="Окно Axel': сборка «Технология+», Mod Doctor нашёл конфликт модов, кнопка «Починить и играть» вверху" width="880">

</div>

## Что умеет

**Сборки, которые не ломают друг друга.** У каждой сборки свои моды, настройки, Java и память.
Vanilla, Fabric, Quilt, Forge (1.14 и новее) или NeoForge и любая версия из официального списка
Mojang, включая 26.x. Нужная Java скачается сама, и Axel' объяснит, почему выбрал именно её.

**Каталог модов и модпаков.** Отдельный экран с Modrinth и CurseForge: поиск, порядок, фильтры
«нужен на клиенте или сервере», категории, страницы. Ставится в выбранную сборку в фоне, по
очереди. Перед установкой модпака видно картинки, список модов, сколько он займёт и сколько
памяти ему дать, а перед обновлением мода — что в нём нового. Кнопка «Больше FPS» сама подберёт
Sodium, Lithium и другие оптимизации под версию игры. Импорт `.mrpack` и zip-модпаков, экспорт
своей сборки в `.mrpack`.

**Mod Doctor.** Проверяет сборку до запуска и находит несовместимые моды, пока игра не упала.
Если всё-таки упала — разбирает краш, называет виновника и предлагает «Починить и играть».
Не понятно, кто виноват? «Найти виновника краша» выключает моды по половинам — обычно хватает
3–6 запусков. Моды проверяются на известные вирусы (Fractureiser): заражённый файл не попадёт
в сборку и не запустится.

**История, откат и корзина.** Axel' запоминает каждое изменение сборки, а на карте истории видно,
когда что поменялось. Удалённая сборка лежит в корзине целиком (по умолчанию 30 дней), а по
истории её можно вернуть в любой момент, даже через год. Перед изменениями модов делается снимок —
откатиться можно в один клик.

**Миры не теряются.** Миры лежат отдельно от сборок: удалили сборку — миры на месте, их можно
перенести в другую сборку той же версии. Бэкапы делаются сами перед рискованным запуском, а если
мир сохранён в более новой версии игры, Axel' предупредит.

**Игра с друзьями по коду.** «Создать комнату» даёт код из 5 символов, друг вводит его у себя —
и мир появляется у него в «Сетевой игре». Работает и в одной сети, и через интернет, без
настройки роутера и без модов.

**Играть можно и без интернета.** Если всё уже скачано, сборка запустится без сети. Оборванная
загрузка продолжается с того же места, а о нехватке места на диске Axel' скажет до начала
загрузки.

**Когда что-то пошло не так.** История 20 последних запусков каждой сборки с итогом словами:
«Без ошибок, 2 ч 14 мин» или «Падение через 11 с». Логи без токенов, домашней папки и IP —
можно смело отправить в чат поддержки. Отчёт для поддержки собирается одной кнопкой.

**Мелочи, которые экономят время.** Быстрый переход к любой сборке по ⌘K (Ctrl K), значок в трее
с последними сборками, уведомления «Игра скачана» и «Игра упала», смена аккаунта прямо в шапке
сборки, поиск по настройкам. Сравнение двух сборок, перенос модов и настроек из одной в другую,
общий список серверов для сборок одной версии, папку данных можно перенести на другой диск со
сверкой каждого файла. Клавиатура, светлая и тёмная тема, режим стримера, проверка доступности
по WCAG 2.2 AA.

**Вход.** Microsoft с проверкой, что игра куплена (приложение одобрено Mojang), или Ely.by: тогда
ник и скин в игре берутся из аккаунта Ely.by. Токены лежат только в системном хранилище паролей,
не в файлах.

## Установка

Все версии лежат на [странице релизов](https://github.com/Hewako/axel-launcher/releases).
Миры, сборки и настройки хранятся отдельно, в папке `.axel` в домашней папке: обновление и
удаление программы их не трогают.

Установщики пока не подписаны платным сертификатом, поэтому при первом запуске система
предупредит, что не знает автора. Это ожидаемо — ниже, как пройти дальше.

<details open>
<summary><b>Windows 10 и 11</b></summary>

1. Скачайте `Axel-Launcher-Windows.exe` и запустите.
2. Если появится «Система Windows защитила ваш компьютер» — «Подробнее» → «Выполнить в любом случае».
3. Выберите язык и нажмите «Установить». Пароль администратора не нужен: программа ставится в
   вашу папку, ярлыки появятся на рабочем столе и в «Пуске». Если в системе нет WebView2,
   установщик скачает его сам.

Без установки: распакуйте `Axel-Launcher-Windows-portable.zip` куда угодно и запустите
`Axel Launcher.exe`. На Windows 10 может понадобиться WebView2 — ссылка в `README-portable.txt`
внутри архива.
</details>

<details>
<summary><b>macOS 11 и новее</b> — один файл для Apple Silicon и Intel</summary>

1. Откройте `Axel-Launcher-macOS.dmg` и перетащите Axel' в «Программы».
2. Запустите. macOS скажет, что не может проверить приложение, — нажмите «Готово».
3. «Системные настройки → Конфиденциальность и безопасность», внизу строка про Axel' →
   «Всё равно открыть», подтвердите паролем или Touch ID. Дальше Axel' открывается как обычно.

На macOS 14 и старше проще: правый клик по Axel' в «Программах» → «Открыть».
</details>

<details>
<summary><b>Linux</b> — x86-64, Ubuntu 22.04, Debian 12, Fedora 38 и новее</summary>

- Ubuntu, Debian, Mint: `sudo apt install ./Axel-Launcher-Linux.deb`
- Fedora, openSUSE: `sudo dnf install ./Axel-Launcher-Linux.rpm`
- Любой другой: `chmod +x Axel-Launcher-Linux.AppImage` и запустите. На Ubuntu 22.04 и новее
  AppImage нужна библиотека FUSE 2: `sudo apt install libfuse2` (на 24.04 — `libfuse2t64`).

Для входа нужно системное хранилище паролей — GNOME Keyring или KWallet.
</details>

<details>
<summary><b>Обновление, удаление и проверка файла</b></summary>

**Обновление.** Когда выходит новая версия, внизу окна появляется лента. На Windows, macOS и в
AppImage кнопка «Обновить сейчас» скачает новую версию, проверит её подпись и перезапустит Axel'.
Для `.deb` и `.rpm` кнопка «Скачать» загрузит пакет — поставьте его поверх. Без вашего нажатия
Axel' ничего не обновляет. В «Настройках» можно выбрать канал: «Стабильный» или «Тестовый»
(новые версии раньше остальных).

**Удаление.** Windows — «Параметры → Приложения»; macOS — перетащить из «Программ» в Корзину;
Linux — `sudo apt remove axel-launcher`, `sudo dnf remove axel-launcher` или просто удалить
AppImage. Миры и сборки останутся в `.axel` (`%USERPROFILE%\.axel` на Windows) — если они
больше не нужны, удалите и эту папку.

**Файл не подменён?** В каждом релизе есть `SHA256SUMS.txt`. На macOS и Linux в папке со
скачанным файлом: `shasum -a 256 -c SHA256SUMS.txt --ignore-missing`. На Windows:
`Get-FileHash <файл>` в PowerShell и сравните со строкой в `SHA256SUMS.txt`.
</details>

## Вопросы

<details>
<summary><b>Это бесплатно?</b></summary>

Да, и без рекламы. Axel' — открытый проект под GPL-3.0.
</details>

<details>
<summary><b>Нужна купленная игра?</b></summary>

Только для серверов с проверкой лицензии. Что можно и чего нельзя:

| Как вошли | Одиночная игра и комнаты с друзьями | Серверы с Ely.by | Серверы с проверкой лицензии |
|---|---|---|---|
| Microsoft, игра куплена | да | да, если войти и в Ely.by | да |
| Только Ely.by | да, ник и скин из Ely.by | да | нет |
| Без аккаунта | да, под именем Player | нет | нет |

Аккаунт Microsoft без купленной Minecraft: Java Edition Axel' не примет: покупку он проверяет
при входе.
</details>

<details>
<summary><b>Куда уходят мои данные?</b></summary>

Axel' не собирает статистику и ничего не отправляет разработчику. Он обращается только к
сервисам входа, игры, Java и модов, к GitHub — узнать о новой версии, и к серверам iroh, когда
вы играете в комнате через интернет (игра идёт через них в зашифрованном виде). Полный список —
в [docs/PRIVACY.md](docs/PRIVACY.md).
</details>

<details>
<summary><b>Можно перенести сборки из другого лаунчера?</b></summary>

Да: Axel' импортирует инстансы Prism Launcher и MultiMC, модпаки `.mrpack` (перед установкой
покажет список модов и сколько они займут) и zip-модпаки CurseForge, а папку официального
лаунчера подхватывает без копирования.
</details>

<details>
<summary><b>Почему Windows и macOS ругаются при установке?</b></summary>

Установщики не подписаны платным сертификатом разработчика.
Файлы собираются автоматически на GitHub из открытого кода, а суммы в `SHA256SUMS.txt`
помогут проверить, что файл никто не подменил.
</details>

## Что пока не так

- **Forge** — для Minecraft 1.14 и новее; 1.12.2 и 1.13.2 пока нет.
- **Комната через интернет** может не подняться, если на компьютере включён VPN, который
  пропускает только веб-трафик: тогда она работает только в своей сети.
- **Windows и Linux** проверены автоматикой; вручную каждый релиз проходит на macOS.
- **macOS, Minecraft 1.13–1.17.1** без модов не открывает окно (ошибка самой игры MCL-15163).
  Для Fabric 1.14–1.17.1 Mod Doctor предложит мод-исправление.
- **Каталог CurseForge** есть только в официальных сборках (нужен ключ API); zip-сборки
  CurseForge импортируются везде.

Нашли ошибку — [расскажите о ней](https://github.com/Hewako/axel-launcher/issues/new). Лучше всего с отчётом из
«Логи и краши → Отчёт для поддержки».

## Помочь проекту

Самая полезная помощь — сообщить об ошибке или о том, что неудобно: [задачи](https://github.com/Hewako/axel-launcher/issues).
Хотите поправить код — добро пожаловать, пулреквесты читаем.

![Статистика репозитория: вклад, задачи, пулреквесты и участники за последние 30 дней](https://repobeats.axiom.co/api/embed/cb6d3549708b77e9db997029c7072d1beb00c54a.svg "Repobeats analytics image")

<details>
<summary><b>Собрать из исходников</b></summary>

Нужны Rust (stable) и Node.js 20+.

```bash
cd ui && npm ci && npm run tauri dev
```

Сборка разработчика, разрешающая запуск без входа (только debug, для проверки на своей копии игры):

```bash
cd ui && npm run tauri dev -- --features dev-launch
```

Командная строка:

```bash
cargo run -p axel-core --bin axel -- --help
```

Тесты: `cargo test --workspace` (сетевые помечены `#[ignore]`: `cargo test -- --ignored`).

```
core/   ядро axel-core и CLI axel, без зависимости от интерфейса
ui/     интерфейс Tauri 2 + React; ui/src-tauri — тонкие команды над ядром
docs/   журнал работы, решения, инструкции
```

Как описывать изменения — [docs/COMMITS.md](docs/COMMITS.md), журнал работы —
[docs/PROGRESS.md](docs/PROGRESS.md), как выпускается релиз — [docs/RELEASE_CHECKLIST.md](docs/RELEASE_CHECKLIST.md).
Установщики собирает GitHub Actions по тегу `v*`.
</details>

---

<div align="center">
<sub>
Axel' — открытый проект под <a href="LICENSE">GPL-3.0-or-later</a>.
Не связан с Mojang и Microsoft. Minecraft — товарный знак Mojang AB.
</sub>
</div>
