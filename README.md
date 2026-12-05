<div align="center">

<img src="ui/src-tauri/icons/icon.png" width="112" height="112" alt="">

# Axel'

**Лаунчер Minecraft: Java Edition для тех, у кого больше одной сборки.**

Сборки не мешают друг другу, моды ставятся из Modrinth и CurseForge,<br>
а когда игра падает, Axel' говорит, какой мод виноват, и чинит в один клик.

<sub>An open-source Minecraft: Java Edition launcher for people with more than one modpack. Russian and English interface.</sub>

<br>

[![Версия](https://img.shields.io/github/v/release/Hewako/axel-launcher?label=%D0%B2%D0%B5%D1%80%D1%81%D0%B8%D1%8F&color=53d49f&style=flat-square)](https://github.com/Hewako/axel-launcher/releases/latest)
[![Скачивания](https://img.shields.io/github/downloads/Hewako/axel-launcher/total?label=%D1%81%D0%BA%D0%B0%D1%87%D0%B8%D0%B2%D0%B0%D0%BD%D0%B8%D1%8F&color=53d49f&style=flat-square)](https://github.com/Hewako/axel-launcher/releases)
[![Платформы](https://img.shields.io/badge/Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-555?style=flat-square)](#скачать)
[![Лицензия](https://img.shields.io/github/license/Hewako/axel-launcher?label=%D0%BB%D0%B8%D1%86%D0%B5%D0%BD%D0%B7%D0%B8%D1%8F&style=flat-square)](LICENSE)

<p>
  <a href="https://github.com/Hewako/axel-launcher/releases/latest/download/Axel-Launcher-Windows.exe"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/download-windows-dark.png"><img alt="Скачать для Windows" src="docs/img/download-windows.png" width="240" height="56"></picture></a>
  <a href="https://github.com/Hewako/axel-launcher/releases/latest/download/Axel-Launcher-macOS.dmg"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/download-macos-dark.png"><img alt="Скачать для macOS" src="docs/img/download-macos.png" width="240" height="56"></picture></a>
  <a href="#скачать"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/img/download-linux-dark.png"><img alt="Скачать для Linux: .deb, .rpm, AppImage" src="docs/img/download-linux.png" width="240" height="56"></picture></a>
</p>

[Возможности](#возможности) · [Как выглядит](#как-выглядит) · [Скачать](#скачать) · [Вопросы](#вопросы) · [Что нового](CHANGELOG.md)

<br>

<img src="docs/img/screenshot.png" alt="Окно Axel': сборка «Технология+», Mod Doctor нашёл конфликт модов, кнопка «Починить и играть» вверху" width="900">

</div>

## Возможности

<table>
<tr>
<td width="50%" valign="top">

### Сборки не мешают друг другу

Свои моды, настройки, Java и память у каждой. Vanilla, Fabric, Quilt, Forge (1.14+) и NeoForge,
любая версия Mojang, включая 26.x. Нужная Java скачается сама.

</td>
<td width="50%" valign="top">

### Mod Doctor

Находит несовместимые моды до запуска, а после краша называет виновника. «Починить и играть»
выключит мешающий мод, «Найти виновника краша» вычислит его за 3–6 запусков.

</td>
</tr>
<tr>
<td valign="top">

### Каталог Modrinth и CurseForge

Моды, ресурспаки, шейдеры и модпаки с фильтрами. Перед установкой модпака видно список модов,
размер и нужную память, перед обновлением мода — что в нём нового. «Больше FPS» сам подберёт
Sodium, Lithium и другие оптимизации.

</td>
<td valign="top">

### Миры не теряются

Миры лежат отдельно от сборок: удалили сборку, миры на месте. Их можно перенести в другую сборку
той же версии, а бэкап делается сам перед рискованным запуском.

</td>
</tr>
<tr>
<td valign="top">

### История, откат и корзина

Каждое изменение сборки видно на карте истории. Перед изменением модов делается снимок, откат в
один клик. Удалённая сборка 30 дней лежит в корзине, а из истории её можно вернуть и через год.

</td>
<td valign="top">

### Игра с друзьями по коду

«Создать комнату» даёт код из 5 символов. Друг вводит его, и ваш мир появляется у него в
«Сетевой игре». В одной сети и через интернет, без настройки роутера и без модов.

</td>
</tr>
<tr>
<td valign="top">

### Работает и без интернета

Если всё скачано, сборка запустится без сети. Оборванная загрузка продолжится с того же места,
а о нехватке места на диске Axel' скажет заранее.

</td>
<td valign="top">

### Безопасно

Моды проверяются на известные вирусы (Fractureiser). Входы лежат в системном хранилище паролей,
из логов вырезаются токены, домашняя папка и IP. Обновления приходят с проверкой подписи.

</td>
</tr>
</table>

**И ещё**

- Быстрый переход к любой сборке по <kbd>⌘</kbd> <kbd>K</kbd> или <kbd>Ctrl</kbd> <kbd>K</kbd>, значок в трее с последними сборками
- Уведомления «Игра скачана» и «Игра упала», смена аккаунта прямо в шапке сборки
- Сравнение сборок и перенос модов между ними, общий список серверов для сборок одной версии
- История 20 последних запусков с итогом словами и отчёт для поддержки одной кнопкой
- Поиск по настройкам, светлая и тёмная тема, режим стримера, перенос папки данных на другой диск

## Как выглядит

<table>
<tr>
<td width="50%"><img src="docs/img/screen-mods.png" alt="Вкладка «Моды»: список модов со значками, замечание Mod Doctor и карточка мода"></td>
<td width="50%"><img src="docs/img/screen-catalog.png" alt="Каталог: моды Modrinth для выбранной сборки с фильтрами и категориями"></td>
</tr>
<tr>
<td align="center"><sub><b>Моды</b> · что мешает запуску и как это починить</sub></td>
<td align="center"><sub><b>Каталог</b> · только то, что подходит к сборке</sub></td>
</tr>
<tr>
<td><img src="docs/img/screen-modpack.png" alt="Предпросмотр модпака: версия, число модов, размер загрузки, память и необязательные компоненты"></td>
<td><img src="docs/img/screen-history.png" alt="История сборки: точки изменений по датам и список изменений за выбранный день"></td>
</tr>
<tr>
<td align="center"><sub><b>Модпак</b> · что поставится, ещё до установки</sub></td>
<td align="center"><sub><b>История</b> · что и когда поменялось в сборке</sub></td>
</tr>
</table>

## Скачать

| Система | Скачать | |
|---|---|---|
| **Windows 10 и 11** | [Установщик `.exe`](https://github.com/Hewako/axel-launcher/releases/latest/download/Axel-Launcher-Windows.exe) · [без установки `.zip`](https://github.com/Hewako/axel-launcher/releases/latest/download/Axel-Launcher-Windows-portable.zip) | права администратора не нужны |
| **macOS 11 и новее** | [`.dmg`](https://github.com/Hewako/axel-launcher/releases/latest/download/Axel-Launcher-macOS.dmg) | Apple Silicon и Intel в одном файле |
| **Ubuntu, Debian, Mint** | [`.deb`](https://github.com/Hewako/axel-launcher/releases/latest/download/Axel-Launcher-Linux.deb) | |
| **Fedora, openSUSE** | [`.rpm`](https://github.com/Hewako/axel-launcher/releases/latest/download/Axel-Launcher-Linux.rpm) | |
| **Любой Linux** | [`AppImage`](https://github.com/Hewako/axel-launcher/releases/latest/download/Axel-Launcher-Linux.AppImage) | запускается без установки |

Все версии и контрольные суммы лежат на [странице релизов](https://github.com/Hewako/axel-launcher/releases).

> [!NOTE]
> Установщики не подписаны платным сертификатом, поэтому при первом запуске Windows и macOS
> предупредят, что не знают автора. Как пройти дальше, написано ниже для каждой системы.

> [!TIP]
> Миры, сборки и настройки хранятся отдельно, в папке `.axel` в домашней папке. Обновление и
> удаление программы их не трогают.

<details>
<summary><b>Windows: первый запуск</b></summary>

1. Запустите `Axel-Launcher-Windows.exe`.
2. Если появится «Система Windows защитила ваш компьютер», нажмите «Подробнее» → «Выполнить в любом случае».
3. Выберите язык и нажмите «Установить». Ярлыки появятся на рабочем столе и в «Пуске». Если в
   системе нет WebView2, установщик скачает его сам.

Версия без установки: распакуйте zip куда угодно и запустите `Axel Launcher.exe`. На Windows 10
может понадобиться WebView2, ссылка в `README-portable.txt` внутри архива.
</details>

<details>
<summary><b>macOS: первый запуск</b></summary>

1. Откройте `Axel-Launcher-macOS.dmg` и перетащите Axel' в «Программы».
2. Запустите. macOS скажет, что не может проверить приложение, нажмите «Готово».
3. «Системные настройки → Конфиденциальность и безопасность», внизу строка про Axel' →
   «Всё равно открыть», подтвердите паролем или Touch ID.

На macOS 14 и старше проще: правый клик по Axel' в «Программах» → «Открыть».
</details>

<details>
<summary><b>Linux: установка и что нужно системе</b></summary>

```bash
sudo apt install ./Axel-Launcher-Linux.deb       # Ubuntu, Debian, Mint
sudo dnf install ./Axel-Launcher-Linux.rpm       # Fedora, openSUSE
chmod +x Axel-Launcher-Linux.AppImage            # любой другой, затем запустить файл
```

- x86-64, Ubuntu 22.04, Debian 12, Fedora 38 и новее.
- AppImage на Ubuntu 22.04 и новее нужна FUSE 2: `sudo apt install libfuse2` (на 24.04 `libfuse2t64`).
- Для входа нужно системное хранилище паролей: GNOME Keyring или KWallet.
</details>

<details>
<summary><b>Обновление, удаление и проверка файла</b></summary>

**Обновление.** Когда выходит новая версия, внизу окна появляется лента. На Windows, macOS и в
AppImage кнопка «Обновить сейчас» скачает её, проверит подпись и перезапустит Axel'. Для `.deb` и
`.rpm` кнопка «Скачать» загрузит пакет, поставьте его поверх. Без вашего нажатия Axel' ничего не
обновляет. В «Настройках» можно выбрать канал: «Стабильный» или «Тестовый».

**Удаление.** Windows: «Параметры → Приложения». macOS: перетащить из «Программ» в Корзину.
Linux: `sudo apt remove axel-launcher`, `sudo dnf remove axel-launcher` или удалить AppImage. Миры
и сборки останутся в `.axel` (`%USERPROFILE%\.axel` на Windows); если больше не нужны, удалите и
эту папку.

**Файл не подменён?** В каждом релизе есть `SHA256SUMS.txt`. На macOS и Linux в папке со
скачанным файлом: `shasum -a 256 -c SHA256SUMS.txt --ignore-missing`. На Windows: `Get-FileHash
<файл>` в PowerShell и сравните со строкой в `SHA256SUMS.txt`.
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
|---|:---:|:---:|:---:|
| Microsoft, игра куплена | ✅ | ✅ если войти и в Ely.by | ✅ |
| Только Ely.by | ✅ ник и скин из Ely.by | ✅ | ❌ |
| Без аккаунта | ✅ под именем Player | ❌ | ❌ |

Аккаунт Microsoft без купленной Minecraft: Java Edition Axel' не примет: покупку он проверяет
при входе.
</details>

<details>
<summary><b>Куда уходят мои данные?</b></summary>

Axel' не собирает статистику и ничего не отправляет разработчику. Он обращается только к
сервисам входа, игры, Java и модов, к GitHub (узнать о новой версии) и к серверам iroh, когда вы
играете в комнате через интернет: игра идёт через них в зашифрованном виде. Полный список в
[docs/PRIVACY.md](docs/PRIVACY.md).
</details>

<details>
<summary><b>Можно перенести сборки из другого лаунчера?</b></summary>

Да: Axel' импортирует инстансы Prism Launcher и MultiMC, модпаки `.mrpack` и zip-модпаки
CurseForge, а папку официального лаунчера подхватывает без копирования.
</details>

<details>
<summary><b>Почему Windows и macOS ругаются при установке?</b></summary>

Установщики не подписаны платным сертификатом разработчика. Файлы собираются автоматически на
GitHub из открытого кода, а суммы в `SHA256SUMS.txt` помогут проверить, что файл никто не подменил.
</details>

## Что пока не так

- **Forge** для Minecraft 1.14 и новее; 1.12.2 и 1.13.2 пока нет.
- **Комната через интернет** может не подняться, если включён VPN, который пропускает только
  веб-трафик: тогда она работает только в своей сети.
- **macOS, Minecraft 1.13–1.17.1** без модов не открывает окно (ошибка самой игры MCL-15163).
  Для Fabric 1.14–1.17.1 Mod Doctor предложит мод-исправление.
- **Windows и Linux** проверены автоматикой; вручную каждый релиз проходит на macOS.

> [!TIP]
> Нашли ошибку? [Расскажите о ней](https://github.com/Hewako/axel-launcher/issues/new), лучше
> всего с отчётом из «Логи и краши → Отчёт для поддержки».

## Помочь проекту

Самая полезная помощь — сообщить об ошибке или о том, что неудобно: [задачи](https://github.com/Hewako/axel-launcher/issues).
Хотите поправить код — добро пожаловать, пулреквесты читаем.

<details>
<summary><b>Собрать из исходников</b></summary>

Нужны Rust (stable) и Node.js 20+.

```bash
cd ui && npm ci && npm run tauri dev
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
</details>

![Статистика репозитория: вклад, задачи, пулреквесты и участники за последние 30 дней](https://repobeats.axiom.co/api/embed/cb6d3549708b77e9db997029c7072d1beb00c54a.svg "Repobeats analytics image")

---

<div align="center">
<sub>
Axel' — открытый проект под <a href="LICENSE">GPL-3.0-or-later</a>.
Не связан с Mojang и Microsoft. Minecraft — товарный знак Mojang AB.
</sub>
</div>
