<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/hero-dark.png">
    <img src="docs/hero-light.png" alt="vxe-ctl — DPI stages, buttons and sensor settings of a VXE mouse in a terminal window" width="100%">
  </picture>
</p>

[English](README.md) · **Русский**

Сделано с [Claude Code](https://claude.com/claude-code): ИИ-агент Anthropic для программирования — мой напарник в этом проекте.

# vxe-ctl

Настройка мышей VXE (R1, R1 PRO, R1 PRO MAX, R1SE…) и ATK Dragonfly на донглах Compx (`3554:xxxx`) в Linux: окно
в терминале, команды для скриптов и уведомления о батарее. Один бинарник на Rust.

Протокол взят из веб-драйвера производителя, ATK V HUB (hub.atk.pro). Заметки о нём — в
[`ref/PROTOCOL.md`](ref/PROTOCOL.md).

> Неофициальный проект: не связан с VXE, ATK и Compx. Программа пишет в память мыши, так что сначала `vxe-ctl backup`.

![Вкладка DPI](docs/dpi.png)
![Вкладка кнопок](docs/buttons.png)

## Что можно менять

- **DPI**: до 8 ступеней, от 50 до 26000 с шагом 50, отдельно по X и Y, частота опроса, активная ступень
- **Кнопки**: все шесть (левая, правая, колесо, обе боковые, нижняя) — клик, DPI вверх/вниз/по кругу, прокрутка,
  медиаклавиша или любое сочетание клавиш. Последний левый клик убрать не даст.
- **Сенсор**: базовый или киберспортивный режим, высота отрыва (0,7 / 1 / 2 мм), таймер сна, антидребезг,
  motion sync, ripple control, angle snap, угол сенсора
- **Бэкап**: сохраняет всю память мыши в файл и записывает обратно
- **Батарея**: уведомления на 50, 20, 10, 5 и 100%. Заряд берётся из драйвера ядра `hid-kysona`, если он загружен,
  иначе у самой мыши.

Изменения уходят в мышь сразу, и записываются только те блоки, что действительно изменились.

## Установка

Нужны Rust 1.85+ (`cargo`) и Linux с hidraw.

Дать своему пользователю доступ к донглу (один раз, нужен root):

```bash
echo 'KERNEL=="hidraw*", ATTRS{idVendor}=="3554", TAG+="uaccess"' | sudo tee /etc/udev/rules.d/70-vxe-mouse.rules
sudo udevadm control --reload-rules && sudo udevadm trigger --subsystem-match=hidraw
```

Собрать, поставить в `~/.local/bin` и запустить службу батареи:

```bash
./install.sh          # уведомления на английском
./install.sh --ru     # уведомления на русском
```

## Как пользоваться

`vxe-ctl` открывает окно. `-ru` к любой команде — по-русски.

| Клавиша | Действие |
|---|---|
| Tab, 1–4 | вкладки |
| ↑ ↓ | выбрать настройку |
| ← → | изменить (DPI: с Shift шаг 500) |
| Enter | ввести DPI, переключить или выбрать действие кнопки |
| Del | вернуть кнопке заводское действие |
| r | перечитать настройки из мыши |
| q, Esc | выйти |

Те же настройки командами:

```
vxe-ctl info                  # current settings (key: value lines when piped)
vxe-ctl dpi 1600              # active stage
vxe-ctl dpi 3200 -s 2         # stage 2
vxe-ctl dpi 1600 -y 1200      # different Y
vxe-ctl stages 4
vxe-ctl select 2
vxe-ctl rate 1000             # above 1000 Hz needs a 4K/8K dongle
vxe-ctl mode basic            # basic | competitive | max
vxe-ctl lod 0.7
vxe-ctl sleep 5m
vxe-ctl angle -5              # or: angle off
vxe-ctl debounce 4
vxe-ctl motion-sync off       # angle-snap, ripple the same way
vxe-ctl button                # list the buttons
vxe-ctl button back key:ctrl+c
vxe-ctl button forward media:play
vxe-ctl button bottom default
vxe-ctl backup                # → vxe-<cid>-<mid>-<date>.bin
vxe-ctl restore file.bin
vxe-ctl watch --test          # test notification
```

Лог службы: `journalctl --user -u vxe-battery -f`.

## Ещё не проверено на железе

- Сочетание клавиш на кнопке (`key:…`): формат взят из кода производителя. Если кнопка ведёт себя странно,
  `vxe-ctl button <имя> default` вернёт её.
- Работа мыши по кабелю (проводной режим).
- Модели кроме R1 PRO MAX. Отчёты о других мышах приветствуются.

## Разработка

`cargo test` проверяет протокол, кодирование DPI, действия кнопок, запись только изменённого и логику уведомлений
на настоящем дампе памяти. `VXE_DEMO=1 vxe-ctl` запускает окно на этом дампе без мыши.

## Лицензия

MIT © konzumik
