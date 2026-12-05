<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/hero-dark.png">
    <img src="docs/hero-light.png" alt="vxe-ctl — DPI stages, buttons and sensor settings of a VXE mouse in a terminal window" width="100%">
  </picture>
</p>

**English** · [Русский](README.ru.md)

Built with [Claude Code](https://claude.com/claude-code) — Anthropic's AI coding agent is my pair programmer on this project.

# vxe-ctl

Configure VXE mice (R1, R1 PRO, R1 PRO MAX, R1SE…) and ATK Dragonfly mice on Compx dongles (`3554:xxxx`)
on Linux: a terminal window, commands for scripts, and battery notifications. One Rust binary.

The protocol comes from the vendor's web driver, ATK V HUB (hub.atk.pro). Notes on it are in
[`ref/PROTOCOL.md`](ref/PROTOCOL.md).

> Unofficial: not affiliated with VXE, ATK or Compx. It writes to your mouse's memory, so `vxe-ctl backup` first.

![DPI tab](docs/dpi.png)
![Buttons tab](docs/buttons.png)

## What it can change

- **DPI**: up to 8 stages, 50 to 26000 in steps of 50, separate X/Y values, polling rate, active stage
- **Buttons**: all six (left, right, wheel, both side buttons, bottom) can be a click, DPI up/down/cycle,
  scroll, a media key or any keyboard shortcut. You can't remap away the last left click.
- **Sensor**: basic or competitive mode, lift-off distance (0.7 / 1 / 2 mm), sleep timer, debounce,
  motion sync, ripple control, angle snap, sensor angle
- **Backup**: saves the whole mouse memory to a file and writes it back
- **Battery**: notifications at 50, 20, 10, 5 and 100%. The charge comes from the kernel's `hid-kysona`
  driver when it's loaded, otherwise from the mouse itself.

Changes go to the mouse as you make them, and only the blocks that actually changed get written.

## Install

Needs Rust 1.85+ (`cargo`) and Linux with hidraw.

Give your user access to the dongle (once, needs root):

```bash
echo 'KERNEL=="hidraw*", ATTRS{idVendor}=="3554", TAG+="uaccess"' | sudo tee /etc/udev/rules.d/70-vxe-mouse.rules
sudo udevadm control --reload-rules && sudo udevadm trigger --subsystem-match=hidraw
```

Build, install to `~/.local/bin` and start the battery service:

```bash
./install.sh          # English notifications
./install.sh --ru     # Russian notifications
```

## Use

`vxe-ctl` opens the window. Add `-ru` to any command for Russian.

| Key | Action |
|---|---|
| Tab, 1–4 | switch tabs |
| ↑ ↓ | select a setting |
| ← → | change it (DPI: Shift for steps of 500) |
| Enter | type a DPI, toggle, or pick a button action |
| Del | restore a button to its default |
| r | re-read settings from the mouse |
| q, Esc | quit |

The same settings as commands:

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

Service log: `journalctl --user -u vxe-battery -f`.

## Not tested on hardware yet

- Assigning a keyboard shortcut to a button (`key:…`): the format comes from the vendor's code. If a button
  misbehaves, `vxe-ctl button <name> default` puts it back.
- Using the mouse over the cable (wired mode).
- Models other than the R1 PRO MAX. Reports for other mice are welcome.

## Development

`cargo test` covers the protocol, the DPI encoding, button actions, minimal writes and the notification logic,
using a real memory dump. `VXE_DEMO=1 vxe-ctl` runs the window on that dump without a mouse.

## License

MIT © konzumik
