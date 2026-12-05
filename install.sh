#!/usr/bin/env bash
# Build vxe-ctl, put it into ~/.local/bin and (re)start the battery notification service.
# Usage: ./install.sh [--ru]   (--ru: Russian notifications)
set -euo pipefail
cd "$(dirname "$0")"

lang=""
[[ "${1:-}" == "--ru" || "${1:-}" == "-ru" ]] && lang=" -ru"

cargo build --release
install -Dm755 target/release/vxe-ctl "$HOME/.local/bin/vxe-ctl"

unit="$HOME/.config/systemd/user/vxe-battery.service"
mkdir -p "$(dirname "$unit")"
sed "s|^ExecStart=.*|ExecStart=%h/.local/bin/vxe-ctl watch$lang|" vxe-battery.service > "$unit"
systemctl --user daemon-reload
systemctl --user enable vxe-battery.service >/dev/null 2>&1
systemctl --user restart vxe-battery.service
echo "✓ vxe-ctl $("$HOME/.local/bin/vxe-ctl" --version | cut -d' ' -f2) installed, battery service restarted"

rule=/etc/udev/rules.d/70-vxe-mouse.rules
if [[ ! -f $rule ]]; then
    echo
    echo "One more step needs root — access to the dongle without sudo:"
    echo "  echo 'KERNEL==\"hidraw*\", ATTRS{idVendor}==\"3554\", TAG+=\"uaccess\"' | sudo tee $rule"
    echo "  sudo udevadm control --reload-rules && sudo udevadm trigger --subsystem-match=hidraw"
fi
