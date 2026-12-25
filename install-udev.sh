#!/usr/bin/env bash
# Install the udev rule that grants the local user access to the Inphic IN9
# hidraw nodes (248a:5b2e wired, 248a:5b2f 2.4 GHz wireless).
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
RULE_NAME="70-inphic-in9.rules"
RULE_SRC="${SCRIPT_DIR}/${RULE_NAME}"
RULE_DST="/etc/udev/rules.d/${RULE_NAME}"

if [[ ! -f "${RULE_SRC}" ]]; then
    echo "error: ${RULE_SRC} not found" >&2
    exit 1
fi

if [[ "${EUID}" -ne 0 ]]; then
    echo "error: this script must be run as root: sudo ./install-udev.sh" >&2
    exit 1
fi

install -m 0644 "${RULE_SRC}" "${RULE_DST}"
echo "Installed ${RULE_DST}"

udevadm control --reload-rules && udevadm trigger --subsystem-match=hidraw
echo "Reloaded udev rules and triggered hidraw devices."
echo "If the mouse is still not accessible, reconnect it (or replug the 2.4 GHz dongle)."
