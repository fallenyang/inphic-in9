# Inphic IN9 — Linux configuration tool (GUI + CLI)

A clean, local-first native Rust tool for configuring the **Inphic IN9** gaming mouse on Linux:

- **Wired:** `248a:5b2e`
- **2.4 GHz wireless dongle:** `248a:5b2f`

It talks to the mouse directly through Linux **hidraw** (raw `ioctl` calls, no C HID
libraries, no libusb, no network, no background daemon). Everything lives in one
small binary and one plain-text TOML file.

The protocol implementation follows [`IN9_PROTOCOL.md`](IN9_PROTOCOL.md), the
VA-cited static-analysis specification of the vendor's `Inphic IN9 GM.exe`.
Every packet is a 33-byte HID Feature Report with Report ID `0x0c`.

> **Scope & safety:** this tool only sends verified configuration commands
> (`0x04`, `0x05`, `0x06`, `0x07`, `0x08`, `0x09`, `0x0A`, `0x0B`, `0x0C`, `0x0F`,
> `0x20`). It contains **no firmware-flash, bootloader, DFU, macro-upload, or
> unverified commands**, and it never touches the network.

---

## Features

- **Native GUI** (eframe/egui): quiet, restrained desktop UI with a dark default
  theme and a light theme toggle, custom-painted cards, one calm accent blue,
  and an embedded photo of the IN9. All HID work runs on background threads, so
  the window never freezes.
- **Full CLI** for scripting and headless setups. Every subcommand supports
  `--dry-run`, which prints the exact 33-byte hex packets to stdout **without
  opening `/dev/hidraw*` and without writing the config file**.
- **Live device status**: connection mode, hidraw path, auto-detected sensor chip
  from battery reply byte 15 (e.g. `PAW3325 (0x25)` on the Inphic IN9,
  `PAW3395 (0x95)` on sibling OEM hardware), battery percentage, and charging
  state.
- **Settings covered**
  - Polling rate: 125 / 250 / 500 / 1000 Hz
  - 8 sensor-aware DPI stages: PAW3325 (default) uses the verified discrete
    59-entry table (200–5000 step 100, then 5500–10000); PAW3395 uses
    50–26000 step 50. Enable mask, active stage, and 8 RGB indicator colors
  - All 10 verified IN9 lighting modes with brightness (1–4), speed (1–4),
    direction, and mode-specific colors
  - Lift-off distance (1 / 2 mm)
  - Debounce time (0–30 ms)
  - Sleep timer (3–10 min) and lights-off-while-moving
  - Motion wake-up
  - Button bindings for all 6 physical buttons (mouse buttons, DPI actions,
    DPI Lock, Three Click, Fire Key, Switch Effect, media keys, keyboard/window
    shortcuts, Disable)
- **Left Click safeguard**: saving and applying are refused if no button is
  bound to Left Click.
- **Plain TOML config** at `~/.config/inphic-in9/config.toml` (or
  `$XDG_CONFIG_HOME/inphic-in9/config.toml`, or `--config <PATH>`).

---

## Requirements

- Linux with `hidraw` (`CONFIG_HIDRAW`) and sysfs mounted at `/sys`
- Rust 1.85+ and Cargo (built and tested with rustc 1.100.1)
- For building the GUI: the usual eframe/glow dependencies (X11 or Wayland,
  OpenGL/EGL, `libxkbcommon`). On Arch: `base-devel`, `libxkbcommon`,
  `wayland`, `libx11`, `mesa`. On Debian/Ubuntu: `build-essential`,
  `libxkbcommon-dev`, `libwayland-dev`, `libx11-dev`, `libgl1-mesa-dev`.
- A one-time udev rule so your user can open the IN9 hidraw node (see below).

---

## Build

```bash
cargo build --release
./target/release/inphic-in9 --help
```

The release binary is `target/release/inphic-in9`.

---

## Device permissions (udev)

The IN9 exposes a vendor HID interface (Usage Page `0xFF00`, Report ID `0x0c`) as
a `/dev/hidrawN` node. By default that node is root-only. Install the included
rule once:

```bash
sudo ./install-udev.sh
```

The script copies `70-inphic-in9.rules` to `/etc/udev/rules.d/` and runs:

```bash
udevadm control --reload-rules && udevadm trigger --subsystem-match=hidraw
```

The rule uses `TAG+="uaccess"` (OpenLogi-style) for both `248a:5b2e` and
`248a:5b2f`, so systemd-logind grants the user at the seat access to the hidraw
node. Reconnect the mouse or replug the dongle if it is still not accessible.

If the GUI or CLI hits a permission error, it prints the exact command to run:
`sudo ./install-udev.sh`.

### How the device is found

Nothing is hardcoded to `/dev/hidraw10` or any other node. At runtime the tool
scans `/sys/class/hidraw/hidraw*` and selects nodes where:

1. `device/uevent` has `HID_ID=0003:0000248A:00005B2E` (wired) or
   `HID_ID=0003:0000248A:00005B2F` (wireless), **and**
2. `device/report_descriptor` contains Vendor Usage Page `0xFF00`
   (`06 00 ff`) and Report ID `0x0C` (`85 0c`).

When both are present, the wired device is preferred, mirroring the vendor
tool's handle priority.

---

## GUI

Run with no subcommand:

```bash
./target/release/inphic-in9
./target/release/inphic-in9 --config /path/to/config.toml   # optional
```

- **Sidebar:** device photo, "Inphic IN9", connection badge
  (`USB Wired` / `2.4GHz Wireless` / `Disconnected` / `Permission Denied`),
  sensor chip label, battery + charging indicator, Refresh; navigation for
  **DPI & Sensor**, **Lighting**, **Buttons**, **Config**; footer with the
  Light/Dark toggle, **Reset Defaults**, and **Apply to Mouse**.
- **DPI & Sensor:** polling rate segmented control; 8 DPI rows with active
  radio, enable checkbox (the last enabled stage cannot be disabled), slider,
  snapped numeric value, and RGB swatch picker; LOD height, debounce, sleep
  timer, lights-off-while-moving, and motion wake-up. A muted note explains
  that Angle Snap has no HID command in IN9 firmware.
- **Lighting:** master switch and a grid of all 10 modes; brightness (1–4),
  speed (1–4), direction for Colorful Streaming, and color pickers per mode
  (1 for Steady, 2 for Flicker, 1–7 with `+`/`-` for Breathing, 7 for Colorful
  Steady).
- **Buttons:** one row per physical button (wire IDs 0–5), action dropdown with
  inline controls for DPI Lock, Fire Key (interval 5–255 ms, loops 0–255),
  Media, and Shortcut. A calm warning banner appears and Save/Apply are
  disabled if no button is bound to Left Click.
- **Config:** config file path, Save to Disk / Reload from Disk / Reset to
  Factory Defaults, a read-only monospace TOML preview, and a CLI/udev quick
  reference.
- **Device status** is probed once on startup in a background thread. Apply
  sends the full configuration on a background thread and refreshes the
  battery/sensor readout afterwards.

> The GUI and CLI do **not** auto-save after Apply: use **Save to Disk** (or let
> a CLI setter save) to persist. An "Unsaved changes" marker shows when the
> in-memory configuration differs from what was last loaded/saved.

---

## CLI

```text
inphic-in9 [--dry-run] [--config <PATH>] [--sensor paw3325|paw3395] [COMMAND]
```

- No command → launch the GUI.
- `--dry-run` (global) → print one lowercase 66-character hex packet per line
  to stdout; never opens `/dev/hidraw*` and never writes the config file.
- `--config <PATH>` (global) → use a specific TOML file instead of
  `~/.config/inphic-in9/config.toml`.
- `--sensor paw3325|paw3395` (global) → select the DPI encoding table for
  `--dry-run` or override live sensor detection. `--dry-run` defaults to
  `paw3325`; live hardware auto-detects the sensor from `cmd 0x20` `reply[15]`
  when omitted.

| Command | Description |
|---|---|
| `status` (alias `battery`) | Open the mouse, handshake, query battery/status; print mode, USB ID, path, sensor chip + ID, battery %, charging state. |
| `apply` | Load `config.toml` (factory defaults if missing) and send all 14 packets. |
| `set-polling <125\|250\|500\|1000>` | Set polling rate. |
| `set-dpi [--active <1..8>] [--mask <MASK>] <DPI>...` | Set 1–8 DPI stages (remaining stages padded with the last value). Values must be valid for the detected sensor (or `--sensor`): PAW3325 `200..5000` step 100 plus `5500, 6000, 6400, 7000, 7500, 8000, 8500, 9000, 9500, 10000`; PAW3395 `50..26000` step 50. Without `--mask`, exactly the given stages are enabled. `--mask` accepts hex (`0x3f`, `3f`) or decimal (`63`). Without `--active`, the current active stage is kept if still enabled, otherwise the highest enabled stage is used. |
| `set-dpi-colors <HEX>...` | Set 1–8 indicator colors (`RRGGBB` or `#RRGGBB`); remaining slots padded with the last color. |
| `set-light <MODE> [--brightness 0..3] [--speed 0..3] [--direction 0\|1] [--colors rrggbb,...]` | Set lighting effect and parameters. Modes: `off` (shortcut), `colorful_streaming`, `breathing`, `steady`, `neon`, `snake`, `colorful_steady`, `flicker`, `stars_twinkle`, `wave`. |
| `set-lod <1\|2>` | LOD height in mm. |
| `set-debounce <0..30>` | Debounce time in ms. |
| `set-powerdown <3..10> [--light-off-on-move true\|false]` | Sleep timer and lights-off-on-move. |
| `set-motion-wakeup <on\|off>` | Motion wake-up. |
| `set-button <BUTTON> <ACTION>` | Bind a button. `BUTTON`: `0..5` or `left`, `right`, `middle`, `backward`, `forward`, `dpi`. |
| `reset` | Save factory defaults (equivalent to `default0.psf` + built-in defaults) and apply them. |

Mutating commands validate the whole config, open the device, handshake, save
the updated config, and then send only the packet(s) for the changed setting.
Sequence bytes cycle through `1..=255` and continue after the handshake.

### Button actions

| Action string | Wire code | Notes |
|---|---|---|
| `left_click`, `right_click`, `middle_click`, `backward`, `forward` | `10 01 00`, `10 02 00`, `10 04 00`, `10 08 00`, `10 10 00` | Mouse button emulation |
| `dpi_loop`, `dpi+`, `dpi-` | `40 01 00`, `40 02 00`, `40 03 00` | DPI actions |
| `dpi_lock:<200..1200>` | `50 <dpi/100-1> 00` | Step 100 DPI (aliases `dpilock:800`) |
| `three_click` | `30 32 03` | Preset 50 ms × 3 (aliases `threeclick`) |
| `fire_key:<5..255>:<0..255>` | `30 <interval> <loops>` | Fire Key (alias `firekey:50:3`) |
| `switch_effect` | `60 04 00` | Bytes verified; exact firmware semantics unverified |
| `media:<name>` | `80 <lo> <hi>` | `next`, `prev`, `play_pause`, `stop`, `mute`, `volume_up`, `volume_down`, `select`, `mail`, `calculator` |
| `shortcut:<name>` | `70 <mods> <usage>` / `80 94 01` | `copy`, `paste`, `cut`, `select_all`, `new`, `save`, `print`, `open` (Win+E), `undo`, `close_window` (Alt+F4), `show_desktop` (Win+D), `run` (Win+R), `minimize`, `maximize`, `my_computer` |
| `disable` | `00 00 00` | Disabled (aliases `none`, `off`) |

> **Wire button IDs (important):** the vendor tool swaps profile slots 3 and 4
> before sending. Wire ID 3 is **Backward** (`10 08 00`) and wire ID 4 is
> **Forward** (`10 10 00`), wire ID 5 is the **DPI** button (`40 01 00`). The
> tool's button IDs and config fields follow this wire layout.

### Examples

```bash
# Show device, sensor and battery
inphic-in9 status

# Preview every packet for the default config without touching hardware
# (defaults to PAW3325; add --sensor paw3395 for the PAW3395 table)
inphic-in9 --dry-run apply

# Apply config.toml (sensor auto-detected from cmd 0x20 reply[15])
inphic-in9 apply

# DPI: 6 enabled stages, active stage 3 (1-based), PAW3325 values
inphic-in9 set-dpi --active 3 --mask 3f 400 800 1600 2400 5000 6000

# Override sensor detection explicitly (e.g. PAW3395 up to 26000 DPI)
inphic-in9 --sensor paw3395 set-dpi 800 1600 3200 6400

# Lighting
inphic-in9 set-light colorful_streaming --brightness 2 --speed 1 --direction 1
inphic-in9 set-light breathing --speed 2 --colors 3b82f6,a855f7,ec4899
inphic-in9 set-light steady --colors ff7a00 --brightness 3
inphic-in9 set-light wave
inphic-in9 set-light off

# Sensor & power
inphic-in9 set-lod 1
inphic-in9 set-debounce 4
inphic-in9 set-powerdown 10 --light-off-on-move true
inphic-in9 set-motion-wakeup off

# Buttons
inphic-in9 set-button forward firekey:50:3
inphic-in9 set-button 4 dpilock:800
inphic-in9 set-button middle media:play_pause
inphic-in9 set-button dpi shortcut:copy

# Reset to factory defaults (save + apply)
inphic-in9 reset
```

Dry-run output example (`inphic-in9 --dry-run apply` with defaults):

```text
0c010500010112363f09000f0017001f0031003300330033000000000000000000
0c010600020118ff000000ff000000ff00ffffffff00ff00ffffffffffffff0000
0c0107000301010200000000000000000000000000000000000000000000000000
0c0108000401030122000000000000000000000000000000000000000000000000
...
```

---

## Configuration file (TOML)

Default location: `$XDG_CONFIG_HOME/inphic-in9/config.toml`, otherwise
`~/.config/inphic-in9/config.toml` (falling back to
`./inphic-in9/config.toml` if neither variable is set). Override with
`--config <PATH>`.

Default configuration (matches `default0.psf` plus the vendor tool's built-in
defaults; long arrays are shown compactly here, while the serializer writes one
element per line):

```toml
# Inphic IN9 configuration (local-first, plain TOML)
# DPI values depend on the optical sensor (PAW3325 default: 200..5000 step 100 then 5500..10000;
# PAW3395: 50..26000 step 50); active_dpi_stage is 0-based.
# lighting.brightness and lighting.speed are raw 0..=3 values (the GUI shows 1..=4).
# Button actions: left_click, right_click, dpi_loop, dpi+, dpi-, dpi_lock:800,
# three_click, fire_key:<interval 5..255>:<count 0..255>, media:<name>, disable, ...

polling_rate = 500
active_dpi_stage = 2
dpi_stages = [1000, 1600, 2400, 3200, 5000, 6000, 6000, 6000]
dpi_enabled = [true, true, true, true, true, true, false, false]
dpi_colors = ["#FF0000", "#00FF00", "#0000FF", "#00FFFF", "#FFFF00", "#FF00FF", "#FFFFFF", "#FFFFFF"]
lod_mm = 2
debounce_ms = 12
powerdown_min = 6
lights_off_on_move = false
motion_wakeup = true

[lighting]
mode = "colorful_streaming"
brightness = 1
speed = 1
direction = 0

[lighting.breathing]
colors = ["#3B82F6", "#A855F7", "#EC4899"]

[lighting.steady]
color = "#3B82F6"

[lighting.flicker]
colors = ["#3B82F6", "#F59E0B"]

[lighting.colorful_steady]
colors = ["#FF0000", "#FF7F00", "#FFFF00", "#00FF00", "#00FFFF", "#4F46E5", "#A855F7"]

[buttons]
left = "left_click"
right = "right_click"
middle = "middle_click"
backward = "backward"
forward = "forward"
dpi = "dpi_loop"
```

Notes:

- Colors are `#RRGGBB` strings. The GUI writes arrays one element per line; the
  parser accepts either layout. Missing keys fall back to defaults.
- `brightness` and `speed` are stored as **raw protocol values 0..=3** (the GUI
  displays them as 1..=4, and CLI flags take 0..=3).
- `active_dpi_stage` is 0-based and must point to an enabled stage;
  `dpi_enabled` must have at least one `true`.
- DPI stages must be valid for the mouse's sensor (or the override selected
  with `--sensor`): PAW3325 uses its 59-entry table; PAW3395 uses 50–26000 in
  steps of 50. The default values decode from `default0.psf` through the
  PAW3325 table.
- `lighting.breathing.colors` holds 1–7 colors; `flicker.colors` has 2;
  `colorful_steady.colors` has 7; `steady.color` is 1 color.
- Loading validates everything, including the Left Click safeguard: at least
  one of the six buttons must be `left_click`.

---

## Protocol notes (from `IN9_PROTOCOL.md`)

- 33-byte HID Feature Report, Report ID `0x0c`; normal framing
  `0c 01 <cmd> 00 <seq> 01 <len> <payload...>`. Sequence byte cycles `1..=255`.
- `payload[1] = 0x01` for both wired and wireless (the unreachable `0x00`
  branches in the exe are never emitted).
- Handshake `0x0F`: `0c 01 0f 00 seq 01 01 ff`. Battery query `0x20`:
  `0c 01 20 00 seq 00 00`; write, wait 10 ms, read back 33 bytes.
- Battery reply parser: command `0x20`, byte 3 `0x00`; **sensor ID = reply[15]**
  (`0x25` → PAW3325, the verified Inphic IN9 sensor; `0x95` → PAW3395;
  `0x27` → PAW3327, `0x70` → PAW3370, plus the other IDs from the exe table);
  **battery % = reply[18]** (>100 clamped to 0); **charging state =
  reply[19]** (`1` charging, `2` complete → forces 100 %, `0` normal);
  `M909` flag = bytes 8..=11 equal `"M909"` **and** reply[21] ≠ 0.
- DPI stages `0x05`: length 18; byte 7 =
  `((active_stage + 1) << 4) | popcount(enable_mask)`, byte 8 = enable mask,
  bytes 9..24 = eight 16-bit little-endian wire codes, bytes 25..32 zero.
  - **PAW3325 (`0x25`, default):** verified 59-entry table from the vendor exe
    (`0x40887b..0x4089be`), wire code = table index + 1 (`1..=59`): indices
    0–48 are `(idx+2)*100` DPI (200–5000 step 100); indices 49–58 are
    `5500, 6000, 6400, 7000, 7500, 8000, 8500, 9000, 9500, 10000`.
    Default `default0.psf` stages `[1000, 1600, 2400, 3200, 5000, 6000, 6000, 6000]`
    encode as wire codes `09 0F 17 1F 31 33 33 33`. Exact default packet:
    `0c010500010112363f09000f0017001f0031003300330033000000000000000000`.
  - **PAW3395 (`0x95`):** identity table `code = dpi/50 - 1` for
    50–26000 DPI in steps of 50; the default stages then encode as
    `0c010500010112363f13001f002f003f0063007700770077000000000000000000`.
  - Live hardware detect (`cmd 0x20` reply[15]) picks the table automatically
    on real hardware; `--dry-run` defaults to PAW3325 unless `--sensor` is set.
- DPI indicator colors `0x06`: length `0x18`, eight `R G B` triples at bytes
  7..=30.
- Polling `0x07`: `125 → 0x08`, `250 → 0x04`, `500 → 0x02`, `1000 → 0x01`.
- Lighting `0x08`: 25-byte `L` block at bytes 6..=30 with
  `L[0]` = effect-data length, `L[1]` = mode, and
  **`L[2] = ((brightness + 1) << 4) | ((speed + 1) & 0x0f)`** (high nibble =
  brightness + 1, low nibble = speed + 1). Modes: 0 Off, 1 Colorful Streaming
  (+ direction), 2 Breathing (1–7 colors), 3 Steady (1 color), 4 Neon, 5 Snake,
  6 Colorful Steady (7 fixed RGB slots), 7 Flicker (2 fixed RGB slots),
  8 Stars Twinkle, 9 Wave. The config's `Lighting1OffOn`-style flag is not sent;
  "off" is mode 0.
- LOD `0x09`: length 2, byte 7 = `1` or `2`, byte 8 = `0`.
- Debounce `0x0A`: length 1, raw milliseconds (0–30). This command is
  *Key Debounce*, **not** Angle Snap. Angle Snap is psf-only in the vendor tool
  and has no HID command; the protocol layer deliberately does not implement
  one and nothing is sent for it.
- Power-down `0x0B`: length 2, `[minutes 3..=10, lights_off_on_move 0|1]`.
- Motion wake-up `0x0C`: length 1, `0` or `1`.
- Buttons `0x04`: length 4, `[button_id 0..=5, action0, action1, action2]`, one
  packet per button. No `0x20` (unverified), `0x90` macros (cmd `0x0E` upload
  format unverified), or "switch polling rate" action is emitted.
- `HIDIOCSFEATURE(33)` is followed by a 60 ms sleep; battery queries sleep
  10 ms between set and get.

### Ioctl numbers

Computed in `src/hid.rs` with a `_IOC(dir, type, nr, size)` helper:

- `HIDIOCSFEATURE(33) = _IOC(3, 'H', 0x06, 33) = 0xC0214806`
- `HIDIOCGFEATURE(33) = _IOC(3, 'H', 0x07, 33) = 0xC0214807`

---

## Hardware & Reverse-Engineering Findings

- **Live PAW3325 verification:** testing `status` against the plugged-in Inphic
  IN9 (`248a:5b2e`, `bcdDevice=1.29`, `/dev/hidraw10`) returned
  `Sensor: PAW3325 (0x25) [0x25]`, `Battery: 100%`,
  `Charging: charging complete (100%)`, and
  `Power: M909 charging/power-notify flag set`. The exe's PAW3325 branch
  (`VA 0x40887b..0x4089be`) defines the 59-entry DPI table now used by default.
- **Telink/XCTECH vs BYKC HS6219:** the IN9 is **not** in `open-inphic-driver`,
  which covers 37 BYKC HS6219/HS6239 models on `32c2:0024` / `32c2:0027` with
  Usage Page `0xFF0F`. The Inphic IN9 uses a Telink/XCTECH chip with HID
  Feature Report `0x0C` on Usage Page `0xFF00` and the `248a:5b2e` / `248a:5b2f`
  USB IDs.
- **Shared Delux M800 Pro platform:** the IN9 shares its OEM chip and protocol
  with the Delux M800 Pro (`xb-bx/m800-pro-driver`) and PressPlay NOVA V4
  (`248a:5b2e` / `248a:5b2f`). Sensor type varies across sibling models, so
  this tool always auto-detects it from `cmd 0x20` `reply[15]`.
- **Firmware cross-flash warning:** **never cross-flash firmware from another
  mouse model** (such as Delux M800 Pro PAW3395 or PressPlay NOVA V4 PAW3311)
  onto an Inphic IN9 PAW3325. The optical sensor, PCB pinouts, RGB wiring and
  2.4 GHz dongle pairing differ and a mismatched image can soft-brick the mouse.
  This tool only sends verified configuration commands and has no flash/DFU
  path.

---

## Tests

```bash
cargo test
cargo build --release
./target/release/inphic-in9 --dry-run apply
```

Unit tests cover exact packet hex against the protocol specification (including
the `default0.psf` PAW3325 DPI packet, the PAW3395 default packet, and the
lighting packets), battery reply parsing, both sensor DPI tables and snapping,
all ten lighting mode layouts and the `L[2]` nibble order,
LOD/debounce/power-down/motion-wake-up packets, every verified button action
code, TOML round-trips and validation, CLI parsing including `--sensor`, hidraw
ioctl numbers, uevent/report-descriptor matching, wired-preference ordering, and
embedded PNG decoding. **No test opens a real hidraw or USB device.**

---

## Credits

- **[xb-bx/m800-pro-driver](https://github.com/xb-bx/m800-pro-driver)** — shared
  Telink/XCTECH `248a:5b2e` / `248a:5b2f` chip protocol knowledge and reference
  behavior for this device family (framing, commands, action codes).
- **[AprilNEA/OpenLogi](https://github.com/AprilNEA/OpenLogi)** — inspiration
  for the local-first Rust architecture and the quiet, restrained desktop UI
  design (cards, hairline borders, neutral palette, single calm accent, embedded
  device photo, background-thread HID work).
- The vendor `Inphic IN9 GM.exe` static analysis summarized in
  [`IN9_PROTOCOL.md`](IN9_PROTOCOL.md), which is the source of truth for every
  packet layout implemented here.

This is an independent, unofficial community tool. Inphic is a trademark of its
respective owner. Use at your own risk; configuration commands are sent to the
mouse only when you explicitly run a non-dry-run command or press **Apply to
Mouse**.

## License

[MIT](LICENSE) © 2026 Inphic IN9 Linux Tool Contributors
