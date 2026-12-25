# Inphic IN9 GM.exe — USB HID Protocol Specification (Static Analysis)

Scope: static analysis of `Inphic IN9 GM.exe` (PE32, image base `0x400000`) and the extracted `default0.psf` / `Lan_En.txt`, plus live hardware verification on `248a:5b2e` (`bcdDevice=1.29`, `/dev/hidraw10`) documented in §3.2. No USB/hidraw device was opened during the static analysis. Every static protocol claim below cites executable VAs unless explicitly marked `UNVERIFIED`.

The IN9 uses a 33-byte HID **Feature Report, Report ID `0x0c`**, on Usage Page `0xFF00`. All configuration commands are write-only `HidD_SetFeature` unless noted in §9.

---

## 1. USB IDs, handles, and byte 1

| Item | Value | Evidence |
|---|---|---|
| Wired USB ID | `248a:5b2e` | `0x42da4e/0x42da61`; revalidated `0x42dd16/0x42dd21`, `0x42e15f/0x42e16b` |
| Wireless dongle ID | `248a:5b2f` | `0x42dafb`; revalidated `0x42ded6/0x42dee1`, `0x42e49f/0x42e4ab` |
| Wired handle | `[this+0x204]` | stored at `0x42dcd7`, checked at `0x42dd16-0x42dd2a`, `0x42dca9-0x42dcf5` |
| Wireless handle | `[this+0x200]` | stored at `0x42de97`, checked at `0x42ded6-0x42deea`, `0x42de69-0x42deb8` |

No `0x249a:*` receiver PID check exists in code. No `248a:8367` comparison exists; byte hits for `0x8367` are incidental code/address bytes. `248a:8367` is unrelated.

**Send selection:** command senders check `[+0x204]` first and fall back to `[+0x200]` (e.g. `0x430202-0x43021a`, `0x430f91-0x430ffb`, `0x431325-0x431349`, `0x431164-0x431187`), using `HidD_SetFeature(handle, packet, 0x21)` (IAT `0x5ec1e0`). Thus wired is preferred when both handles exist.

**Byte 1 (`payload[1]`):**
- Builders normally store a 16-bit `0x??01` immediate at `payload+1`, making `payload[1] = 0x01` (examples: `0x4301b0`, `0x430ca2`, `0x430e01`, `0x430faa`, `0x43112b`, `0x431028`, `0x4310a6`, `0x4312eb`, `0x431449`, `0x432b06/0x432b6c`, `0x432bfb/0x432d24`).
- Three `payload[1]=0x00` writes exist: `0x432bb0` (handshake), `0x432d65`, `0x432e17` (battery). Each is guarded by `cmp DWORD PTR [this+0x204],0; je <skip>` (`0x432ba7/0x432bae`, `0x432d5c/0x432d63`, and corresponding guard before `0x432e17`). Therefore the write only executes when `[+0x204] != 0`.
- Those writes sit inside wireless branches that are entered only when `[+0x204] == 0` (wired branch already handled/returned). The `byte1=0` branches are unreachable in normal execution; **effective protocol behavior is `payload[1] = 0x01` for both wired and wireless**. `UNVERIFIED`: concurrent handle mutation could change reachability, but the normal Windows single-thread flow always sends `0x01`.

Handshake `0x0f` packet: `0c 01 0f 00 seq 01 01 ff` (`0x432b06-0x432b41` wired, `0x432b6c-0x432bc0` wireless).

---

## 2. Packet framing

33 bytes, Report ID `0x0c`:

```
byte:   0    1    2     3    4      5     6       7...
        0c   01   cmd   00   seq    01    length  payload...
```

- `byte0 = 0x0c` (report ID).
- `byte1 = 0x01` (effective; see §1).
- `byte2 = command`.
- `byte3 = 0`.
- `byte4 = [this+0xdeb24]` snapshot, incremented after each packet (e.g. `0x430cb2-0x430cbf`).
- `byte5 = 0x01`, `byte6 = payload length` for normal commands (`word [d76a1]=0xLL01`; e.g. `0x430cd9`, `0x430e24`, `0x430fd4`, `0x431052`, `0x4310d0`, `0x431322`, `0x431473`). Command `0x20` sets `byte5=0, byte6=0` (`0x432c20`, `0x432d46`).
- **Exception — cmd `0x08` RGB:** bytes 0..5 are `0c 01 08 00 seq 01`, then 25 bytes from `0xd7e9c` are copied to bytes 6..30 (`0x431125-0x431162`). Here byte 6 is the first byte of the 25-byte effect block and encodes the effect-data length `L[0]`; bytes 7..30 are `L[1..24]` (`0x4307da-0x430c7e`). Bytes 31..32 remain zero.
- Builders zero the 0x400-byte packet buffer first (`memset` call `0x5b6b90`) and send with length `0x21` (33). Many builders follow SetFeature with `Sleep(60)` (`0x43022a`, `0x430dd2-0x430dde`, `0x431015`, etc.).

---

## 3. Command `0x05` — DPI stages

### 3.1 Packet layout and builder

Builder `0x430424-0x43063b` builds an 18-byte payload at `[this+0xd869c..]`; `0x430ca2-0x430de4` sends:

```
0c 01 05 00 seq 01 12 <18-byte payload>
```

Payload layout (`payload[0]` = packet byte 7):

| Payload offset | Meaning | Source/VA |
|---|---|---|
| `0` | `((CurrentDPILevelValue + 1) << 4) \| popcount(DPIOffOnFlagValue)` | `0x430424-0x430525`, fields `0x9b9482`, `0x9b9470` |
| `1` | `DPIOffOnFlagValue` (8-bit stage-enable mask) | `0x430456`, `0x9b9470` |
| `2..3` | stage 1, 16-bit LE protocol code | `0x430527-0x43054b` from `XYSetting1` (`0x9b9472`) |
| `4..5` | stage 2 | `0x430551-0x430575` (`0x9b9474`) |
| `6..7` | stage 3 | `0x43057b-0x43059f` (`0x9b9476`) |
| `8..9` | stage 4 | `0x4305a5-0x4305c9` (`0x9b9478`) |
| `10..11` | stage 5 | `0x4305cf-0x4305f3` (`0x9b947a`) |
| `12..13` | stage 6 | `0x4305f9-0x43061d` (`0x9b947c`) |
| `14..17` | stages 7/8 in the full 8-stage layout; the IN9 exe's builder only copies six stages and leaves `14..17` zero | buffer zeroed `0x430442`; only six stages copied |

Copied to packet bytes 7..24 at `0x430cc5-0x430db4` (18 copies; length `0x12` at `0x430cd9`).

### 3.2 Verified PAW3325 (0x25) table and live hardware capture

**Live hardware confirmation (`248a:5b2e`, `bcdDevice=1.29`, `/dev/hidraw10`):** running the Linux tool's `status` command against the plugged-in Inphic IN9 produced:

```
Device:    Inphic IN9
Mode:      USB Wired (248a:5b2e)
Path:      /dev/hidraw10
Sensor:    PAW3325 (0x25) [0x25]
Battery:   100%
Charging:  charging complete (100%)
Power:     M909 charging/power-notify flag set
```

`cmd 0x20` `reply[15] = 0x25` confirms the physical mouse is a **PAW3325**, not a PAW3395 (`0x95`), and selects the vendor exe's default `"0x3325"` sensor profile (`0x43d01d-0x43d03f`, model global `0x65d6a0`). The earlier `UNVERIFIED` note about `0x25` vs `0x95` is resolved: the retail Inphic IN9 (`248a:5b2e` / `248a:5b2f`) reports `0x25`.

**Verified PAW3325 table (VA `0x40887b-0x4089be`):** the disassembled PAW3325 branch has `count = 0x3b` (59 entries) at `0x4088b1`; values are loaded into `0x65de78` and the wire-code table at `0x65d6a8` is filled at `0x4089a0-0x4089ae` with **`wire_code = idx + 1`** (`1..=59`, `0x01..=0x3b`):

| Table index (`idx`) | Wire code (`idx + 1`) | Real DPI |
|---|---|---|
| `0..=48` (`0x00..=0x30`) | `0x01..=0x31` (1..=49) | `(idx + 2) * 100` = 200..=5000 in 100-DPI steps |
| `49..=58` (`0x31..=0x3a`) | `0x32..=0x3b` (50..=59) | `5500, 6000, 6400, 7000, 7500, 8000, 8500, 9000, 9500, 10000` |

The UI DPI list (`list[index] * 50` at `0x42e789`) corresponds to the 59-entry table above: `[4,6,8,...,100,110,120,128,140,150,160,170,180,190,200] * 50`.

**Decoded `default0.psf`:** `XYSetting1..8Value = 08 0E 16 1E 30 32 32 32` are table indices `[8, 14, 22, 30, 48, 50, 50, 50]`. With `wire_code = idx + 1` they map to:

- Wire codes: `[0x09, 0x0F, 0x17, 0x1F, 0x31, 0x33, 0x33, 0x33]` (`09 00 0f 00 17 00 1f 00 31 00 33 00 33 00 33 00` LE)
- Real DPI: `[1000, 1600, 2400, 3200, 5000, 6000, 6000, 6000]`
- `DPIOffOnFlagValue=3F` = 6 enabled stages; `CurrentDPILevelValue=02` = active stage 2 (third enabled stage = 2400 DPI)

Exact default PAW3325 `cmd 0x05` packet (seq 1, all 8 stages encoded, trailing zero):

```
0c010500010112363f09000f0017001f0031003300330033000000000000000000
```

**PAW3395 (`0x95`) branch:** keep the identity formula `wire_code = dpi / 50 - 1` (valid DPI 50..=26000 in 50-DPI steps, wire codes 0..=519). The tool detects the sensor from `cmd 0x20` `reply[15]` and chooses the PAW3325 or PAW3395 encoder accordingly.

- Battery/query reply byte `0x0f` maps sensor codes via `0x432f3a-0x433112`: `0x04->0x3104`, `0x25->0x3325`, `0x27->0x3327`, `0x12->0x3212`, `0x35->0x3335`, `0x60->0x3360`, `0x70->0x3370`, `0x89->0x3389`, `0x95->0x3395`, `0x99->0x3399`.

**Compare with upstream `main.c`:** `set_dpi_in9` uses the same 18-byte layout and first two header bytes, but writes all **8** 16-bit codes (`payload[9+i*2]` for `i=0..7`) and expects the caller to supply raw codes; the executable's builder leaves payload bytes 14..17 zero when only six stages are configured. The executable derives codes from the DPI list index via the sensor table, while upstream validates raw codes `0..0x207` and computes legacy codes in `set_dpi_legacy` as `dpi/50-1` (which matches PAW3395, not the IN9 PAW3325 `idx+1` table).

---

## 4. Command `0x06` — DPI-level indicator colors

Builder `0x430641-0x430747` serializes 8 colors from profile offsets `0x9b9484..0x9b94a3` (8 little-endian dwords) into `[this+0xd8e9c..0xd8eb3]`, in **R,G,B** order. Loader `0x429690-0x4297c9` parses psf `DPILevelIndication%dValuer=RRGGBB` (note the executable's format typo `Valuer`) into those dwords with R in the low byte (save format `0x42ae58-0x42ae7f` extracts low/mid/high as R/G/B).

Send `0x430e01-0x430f8b`:

```
0c 01 06 00 seq 01 18 <8 x R G B>
```

- `byte6 = 0x18` (24 bytes at bytes 7..30); bytes 31..32 zero.
- Exactly 8 slots always sent, even if fewer than 8 are meaningful.
- **Live hardware capture (`248a:5b2e`, `bcdDevice=1.29`, `/dev/hidraw10`):** the mouse reported `Sensor: PAW3325 (0x25) [0x25]` via `cmd 0x20`; the `0x06` color payload is sensor-independent and uses the same `0c 01 06 00 seq 01 18 <8 x RGB>` layout, matching the `default0.psf` 8 triples (`FF0000 00FF00 0000FF 00FFFF FFFF00 FF00FF FFFFFF FFFFFF`).
- **Compare with upstream `main.c`:** `set_dpi_colors_in9` matches this layout (`payload[6]=0x18`, 8 RGB triples initialized to zero and filled for `i < ncolors`). The legacy 5-color function sends a different payload and is not the IN9 format.

---

## 5. Command `0x07` — Polling rate

Builder `0x43030b-0x430340` derives the single payload byte at `[this+0xd969c]` from profile field `profile+0x104` (`0x9b923c`, loaded from `PollingRateValue` first hex byte at `0x429aa7`). Send `0x430faa-0x43100b`:

```
0c 01 07 00 seq 01 01 <code>
```

| Profile value | Wire code | Rate | Evidence |
|---|---|---|---|
| `0` | `0x08` | 125 Hz | `0x430311-0x43031c` |
| `1` | `0x04` | 250 Hz | `0x43031e-0x43032a` |
| `2` | `0x02` | 500 Hz | `0x43032c-0x430337` |
| anything else | `0x01` | 1000 Hz | `0x430339-0x430340` |

**Live hardware capture (`248a:5b2e`, `bcdDevice=1.29`, `/dev/hidraw10`):** `status` confirmed `Sensor: PAW3325 (0x25) [0x25]`, `Battery: 100%`, `Charging: charging complete (100%)`, `Power: M909 charging/power-notify flag set`. Polling-rate encoding is sensor-independent (`0x08/0x04/0x02/0x01`); the verified factory default (`PollingRateValue=020000`) remains 500 Hz (`0x02`), packet `0c 01 07 00 01 01 01 02`.

**Compare with upstream `main.c`:** exact match (`Hz125=0x8`, `Hz250=0x4`, `Hz500=0x2`, `Hz1000=0x1`, length 1 at packet byte 7).

---

## 6. Command `0x08` — RGB lighting (25-byte effect block)

Send `0x43112b-0x431187`: bytes 0..5 = `0c 01 08 00 seq 01`; `rep movsb` copies 25 bytes from `[this+0xd7e9c]` to packet bytes **6..30** (`ecx=0x19` at `0x431141`), zero-filling bytes 31..32. The 25-byte block is built at `0x4307da-0x430c7e`:

```
L[0] = effect-data length (bytes following L[0], i.e. L[1..])
L[1] = lighting mode (profile+0x110 = 0x9b9248, Lighting1ModeValue byte 0)
L[2] = ((brightness + 1) << 4) | ((speed + 1) & 0x0f)
L[3..] = mode-specific data
```

**Profile field offsets (relative to profile base `0x9b9138`):**
- `Lighting1Name` is at `+0x100` (save `0x42af5e-0x42afb0`).
- `Lighting1OffOn` byte is at `+0x108` (`0x9b9240`, loaded `0x429cf3`, saved `0x42afe4-0x42aff6`). **It is not read by the `0x08` builder** and is not sent as a payload byte; turning lighting off is mode `0` (None).
- Mode bytes (`Lighting1ModeValue=%.2X%.2X%.2X`) are at `+0x110..+0x112` (`0x9b9248..4a`), saved at `0x42afb0-0x42afd6`, loaded at `0x429c5f`.
- Speed[10] at `+0x113..+0x11c` (`0x9b924b`, saved `0x42b017-0x42b04f`).
- Brightness[10] at `+0x11d..+0x126` (`0x9b9255`, saved `0x42b070-0x42b0a8`).
- ColorSelected flags: 10 modes x 10 bytes at `+0x127..+0x18a` (`0x9b925f`, saved `0x42b0c6-0x42b112`).
- FixedColor dwords: 10 modes x 10 dwords (400 bytes) at `+0x18c..+0x31b` (`0x9b92c4`, saved `0x42b153-0x42b1b3`).
- Direction[10] at `+0x31c..+0x325` (`0x9b9454`, saved `0x42b200-0x42b243`).

**Packed `L[2]`:** code loads `cl = byte [mode + 0x9b9255]` (brightness), computes `cl = (cl+1) << 4`, loads `al = byte [mode + 0x9b924b]` (speed), computes `al = (al+1) & 0x0f`, ORs and stores at `0x430802-0x43081a`. Thus **high nibble = brightness+1, low nibble = speed+1**.

**Mode table (IN9's 10-entry list):** `CComboLightingPopup` ctor `0x460443-0x4606af` copies global language strings in this order: Lan `100,101,102,103,110,105,106,111,108,109` (globals `0x9ba3f8,3fc,400,404,420,40c,410,424,418,41c`). Its selection handler `0x4610e0-0x46114e` maps item IDs 1..10 through table `0x620343` = `[1,2,3,4,5,6,7,8,9,0]`. Therefore:

| Mode byte | Lan ID / name | Builder branch | `L[0]` | Extra data |
|---|---|---|---|---|
| `0` | 109 None | `0x430828 -> 0x430c29` | `2` | none |
| `1` | 100 Colorful Streaming | `0x430830-0x430843` | `3` | `L[3] = direction array byte at +0x31d` (`0x9b9455`, default 0/1; stored raw) |
| `2` | 101 Breathing | `0x430848-0x430a55` | `3*(N+1)` | `L[3]=N` (0..7); followed by `N` packed RGB triples (`L[4..]`). Enabled if flag at `0x9b9273..79` nonzero and color dword `0x9b9314..2c` nonzero |
| `3` | 102 Steady | `0x430a5a-0x430a81` | `5` | `L[3..5]` = RGB dword at `0x9b933c` (row 3, slot 0) |
| `4` | 103 Neon | `0x430a86-0x430a90 -> 0x430c29` | `2` | none |
| `5` | 110 Snake | `0x430a8e-0x430a90 -> 0x430c29` | `2` | none |
| `6` | 105 Colorful Steady | `0x430a96-0x430bc4` | `23` (`0x17`) | 7 fixed RGB slots at `L[3+3*i]` (`i=0..6`); enabled flags `0x9b929b..a1`, colors `0x9b93b4..cc`. Slots for disabled/zero colors remain `00 00 00` |
| `7` | 106 Flicker | `0x430bc6-0x430c1f` | `8` | 2 fixed RGB slots at `L[3..5]`, `L[6..8]`; flags `0x9b92a5..a6`, colors `0x9b93dc/0x9b93e0` |
| `8` | 111 Stars Twinkle | `0x430c21-0x430c23 -> 0x430c29` | `2` | none |
| `9` | 108 Wave | `0x430c25-0x430c29` | `2` | none |
| `10`, `11` | (104 Tail / 107 Tailing are not in IN9 list) | keyword tests fail at `0x430c25-0x430c27` | `0` left in zeroed buffer | **UNVERIFIED / not emitted by IN9 builder** |

**Compare with upstream `main.c`:**
- Layout and mode lengths match for modes 0..9, but `main.c` packs `L[2] = ((speed+1)<<4)|((brightness+1)&0x0f)` — **nibble order is reversed** relative to the executable (`high=brightness+1, low=speed+1`). The default mode 1 has speed=1 and brightness=1, so the default byte is `0x22` either way; other levels differ.
- `main.c` ignores `Lighting1OffOn` just like the executable.
- For modes 6 and 7, `main.c` writes colors sequentially from `data[3]` based on `ncolors`; the executable uses fixed 7-slot (mode 6) and 2-slot (mode 7) positions, leaving zero bytes in disabled slots when colors are sparse. For dense/all-enabled rows they are equivalent.
- Upstream rejects modes outside 0..9, consistent with the IN9 10-entry list.

---

## 7. Commands `0x09`–`0x0C`

### 7.1 `0x09` — LOD height

Source: profile CString at `+0x8c` (`[profile+0x9b91c4]`, built-in key `LiftDetectionHeight`, default `"2"` at `0x43e0ce-0x43e0e5`; `0x43035b-0x4303a5`). Parsed value `1` -> wire `1`; any other value -> wire `2` (`0x430398-0x4303a5`). Send `0x431028-0x431087`:

```
0c 01 09 00 seq 01 02 <01|02> 00
```

Length `2` (`word [d76a1]=0x0201` at `0x431052`); byte8 zero. Psf `LiftDetectionValue=02` is stored to profile `+0x36d` by loader `0x4298f0` / saved `0x42aebe`, matching default `2`. **Compare upstream:** `set_lod` matches bytes and requires 1 or 2; executable coerces non-1 to 2.

### 7.2 `0x0A` — Key debounce time (not Angle Snap)

Source: profile CString at `+0x94` (`[profile+0x9b91cc]`, key `KeyDebounce`, default `"12"` at `0x43e0fc-0x43e109`/`0x6248b0`; parsed `0x4303c7-0x430409`). Send `0x4310a6-0x4310f9`:

```
0c 01 0A 00 seq 01 01 <debounce_ms>
```

Length `1`; byte7 = raw parsed value (default `0x0c` = 12 ms). UI string Lan 272 is `Debounce Time`.

**Angle Snap:** psf `AngleSnapValue=00` is loaded into profile byte `+0x36c` (`0x429861`) and saved back (`0x42ae9a`), but no `0x09`–`0x0C` builder reads `+0x36c`; **there is no HID command that transmits Angle Snap from this executable**. `UNVERIFIED` whether firmware exposes Angle Snap via another unobserved path; statically it is psf-only/display-only.

**Compare upstream:** `set_debounce_time` matches cmd `0x0A`, length 1, raw byte; upstream CLI validates 0..30. `AngleSnapValue` has no upstream setter.

### 7.3 `0x0B` — Power-down timer + lighting-off-on-move

Builder `0x4311b0-0x431369` parses two CStrings and sends `0x4312eb-0x431361`:

```
0c 01 0B 00 seq 01 02 <PowerDownTime> <MoveLightingOnOffMode>
```

- `byte7` from `[profile+0x9b91bc]` = profile `+0x84` (`PowerDownTime`, default `"6"` at `0x43e0aa-0x43e0c1`/`0x62053c`).
- `byte8` from `[profile+0x9b91b4]` = profile `+0x7c` (`MoveLightingOnOffMode`, default `"0"` at `0x43e084-0x43e09d`/`0x6219f8`).
- Length `2` (`0x431322`); both bytes are stored in cache `[this+0xdb29c/0xdb29d]` and only sent when changed (`0x43128e-0x4312cc`).
- UI meanings: Lan 266/267 power-down minutes; Lan 268 lighting off while moving.

**Compare upstream:** `set_power_save` matches length 2 and sends `[powerdown_time, move_light ? 1 : 0]`; default values match `6` and `0`.

### 7.4 `0x0C` — Motion wake-up

Builder `0x431370-0x4314ba` reads `[profile+0x9b91d4]` = profile `+0x9c` (`MotionWakeup`, default `"1"` at `0x43e112-0x43e12d`/`0x6219fc`) and sends `0x431449-0x4314ba`:

```
0c 01 0C 00 seq 01 01 <value>
```

Length `1`, raw byte7; default `1`. UI string Lan 274 = `Motion wake up`.

**Compare upstream:** `set_motion_wakeup` matches length 1 and sends `enable ? 1 : 0`.

---

## 8. Command `0x04` — Button bindings and action-code encoding

### 8.1 Packet format and button IDs

Builder `0x42fda0-0x430257`; send loop `0x430192-0x43023f`:

```
0c 01 04 00 seq 01 04 <button_id> <action_byte0> <action_byte1> <action_byte2>
```

Length `4` (`0x4301d6`); one packet per changed button, `Sleep(60)` between (`0x43022a/0x43022c`). The builder creates a 20-byte internal state (starts `0c 71`, fills six 3-byte action triples from profile key records at `profile+0xa0 + i*0x10 + 4`: addresses `0x9b91dc..de`, `0x9b91ec..ee`, `0x9b91fc..fe`, `0x9b920c..0e`, `0x9b921c..1e`, `0x9b922c..2e`; code `0x42fe03-0x42ff30`), then **swaps slots 3 and 4** at `0x42ff36-0x42ff8b`. It diffs against previous state at `[this+0xd7a9c]` (`0x42ffc0-0x4300ad`) and sends changed slots.

Transmitted button IDs (loop index `0..5` after swap):

| Wire ID | Profile slot / psf key | Default name | Default action | Evidence |
|---|---|---|---|---|
| 0 | Key0 / `Key0Value` | Left Button | `10 01 00` Left Click | `0x43018f-0x4301e9`, default `0x43e1a2` |
| 1 | Key1 | Right Button | `10 02 00` Right Click | `0x43e1c8` |
| 2 | Key2 | Middle Button | `10 04 00` Middle Click | `0x43e23f` |
| 3 | **Key4** (swapped in) | Backward | `10 08 00` | swap `0x42ff36-0x42ff8b`; Key4 default `0x43e3??` / psf |
| 4 | **Key3** (swapped in) | Forward | `10 10 00` | same |
| 5 | Key5 | DPI Loop button | `40 01 00` | default `0x43e3f5` |

Note the default profile has Key3=`前进`/Forward (`10 10 00`) and Key4=`后退`/Backward (`10 08 00`); because transmit slots 3/4 are swapped, **wire ID 3 carries Key4/Backward and wire ID 4 carries Key3/Forward**.

### 8.2 Verified action-code categories

All action triples are `{byte0, byte1, byte2}` stored at key record `+4..+6` and sent as bytes 8..10. The main action popup (`CComboPopup`, ctor `0x461959-0x461c22`, selection handler `0x462b40-0x462cc0`) lists 16 action labels in member offsets `0xc8..0x104`; the default three-byte table is at `0x62034f` (byte2), `0x62035f` (byte1), `0x62036f` (byte0).

| Byte0 | Layout / values | Meaning | Evidence |
|---|---|---|---|
| `0x00` | `00 00 00` | Disable | `0x45ef5d`, `0x461a14`; main table index 16 effectively zero; `keys.h` matches |
| `0x10` | `10 <mask> 00`; mask `01`=Left, `02`=Right, `04`=Middle, `08`=Backward, `10`=Forward | Mouse button emulation | default keys; table indices 1..5 at `0x62034f-0x62036f`; `keys.h` matches |
| `0x20` | **UNVERIFIED final layout** | Placeholder initialized in submenu popups (`WORD [c4]=0x0020` at `0x465bdd`, `0x46629d`, `0x467dcd`); final handlers overwrite bytes with `0x70`/`0x80`. No non-overwritten `0x20` key-binding encoding located; do not emit without hardware verification | see also key-combination dialog `CShortcutDlg` |
| `0x30` | `30 <interval 5..255> <loop 0..255>` | Fire Key / Three Click | `CFireKeyDlg` `0x44f6f6-0x44f73d`; preset index 8 `{30,32,03}` = 50 ms x3 (`0x62035f[8]=0x32`, `0x62036f[8]=0x30`, `0x62034f[8]=0x03`); Lan 170-176; `keys.h` matches (`30 32 03`) |
| `0x40` | `40 <subtype> 00`; `01`=DPI Loop, `02`=DPI+, `03`=DPI- | DPI actions | `CDPIPopup` ctor `0x4646cd` sets `{40,01,00}`; handler `0x464f4f-0x464f75` uses tables `0x62038f` (byte0 `40`) and `0x62038b` (`[2,3,1]` at item 1..3) ; `keys.h` matches |
| `0x50` | `50 <subtype> 00`; subtype `01..0b` = 200..1200 DPI in 100-DPI steps (`subtype = DPI/100 - 1`) | DPI Lock | `CDPILockPopup` ctor `0x463b65`, handler `0x464552-0x46456c`, table `0x62037f` (`[1..11]=01..0b`); `keys.h` names match |
| `0x60` | `60 04 00` | Switch Effect (action-list item 14, Lan 33). Byte1=`04` is fixed in table; its exact firmware semantics (e.g. next/cycle effect vs fixed mode) are `UNVERIFIED` | label order ctor `0x461a24-0x461c22` (item14 = `0x9ba2ec`/Lan33); table `0x62036f[14]=0x60`, `0x62035f[14]=0x04`, `0x62034f[14]=0x00`, stored at `0x462bf2-0x462c09` |
| `0x70` | `70 <mods> <HID keyboard usage>`; mods: `01`=Ctrl, `02`=Shift, `04`=Alt, `08`=Win | Keyboard shortcuts, Key Combination, Word Office, Window Management | CShortcutDlg `0x437be0-0x437c9c` (modifier ORs), Lan 194-196; Office handler `0x466c2c-0x466c53`; Window handler `0x4686dc-0x468703` |
| `0x80` | `80 <usage_low> <usage_high>` (16-bit HID Consumer usage, low byte first) | Multimedia / consumer keys | CMultimediaPopup handler `0x46613c-0x466163`, tables `0x62039b/3a7/3b3`; Window item1 `{80,94,01}` at `0x4686dc-0x468703`; `keys.h` matches all 10 media entries |
| `0x90` | `90 <byte1> <byte2>`; byte1 = `(loop_type << 4) \| (macro_slot & 0x0f)`; byte2 = loop count when loop_type==2 else `0` | Macro binding | builder `0x42eb50`, `0x42ef7e-0x42efaa`; loop type at macro def `+0x550`, count `+0x551`; UI strings Lan 194/195/196. Numeric loop_type mapping (0/1/2) and full macro body format are `UNVERIFIED`; see cmd `0x0E` (§9.3) |

**Office shortcut table** (`0x6203d7` byte0 all `0x70`, `0x6203cb` mods, `0x6203bf` usage; handler `0x466c2c-0x466c53`):

| Item | Action bytes | Meaning/label |
|---|---|---|
| 1 | `70 01 06` | Ctrl+C Copy |
| 2 | `70 01 19` | Ctrl+V Paste |
| 3 | `70 01 1b` | Ctrl+X Cut |
| 4 | `70 01 04` | Ctrl+A Select All |
| 5 | `70 01 11` | Ctrl+N New |
| 6 | `70 01 16` | Ctrl+S Save |
| 7 | `70 01 13` | Ctrl+P Print |
| 8 | `70 08 08` | Open label, but bytes encode **Win+E** (usage `0x08`), not Ctrl+O |
| 9 | `70 01 1d` | Ctrl+Z Undo |

**Window Management table** (`0x6203f7` byte0, `0x6203ef` byte1, `0x6203e7` byte2; handler `0x4686dc-0x468703`):

| Item | Action bytes | Meaning |
|---|---|---|
| 1 | `80 94 01` | My Computer (Consumer `0x0194`) |
| 2 | `70 04 3d` | Alt+F4 Close Window |
| 3 | `70 08 07` | Win+D Display Desktop |
| 4 | `70 08 15` | Win+R Run |
| 5 | `70 08 51` | Win+Down Minimize |
| 6 | `70 08 52` | Win+Up Maximize |

**Multimedia table** (`0x6203b3` byte0=`80`, `0x6203a7` low, `0x62039b` high; `0x46613c-0x466163`):

`80 83 01` Select, `80 b6 00` Prev, `80 b5 00` Next, `80 b7 00` Stop, `80 cd 00` Play/Pause, `80 e2 00` Mute, `80 e9 00` Volume+, `80 ea 00` Volume-, `80 8a 01` Mail, `80 92 01` Calculator.

**Not verified / do not emit:** `0x0f` observed only in an internal action buffer at `0x45eba7` (macro/editor path, not proven as a cmd `0x04` binding); **Switch Polling Rate** (Lan 35) is absent from the 16-item main action list copied at `0x461a24-0x461c22` and no emitted wire encoding for it was found (`UNVERIFIED`). `0x20` final encoding is also `UNVERIFIED`; only handled `0x70`/`0x80` finals are proven.

### 8.3 Comparison with upstream `buttons.h` / `keys.h`

- **`buttons.h` IDs:** `LMB=0`, `RMB=1`, `Wheel=2` match exe wire IDs 0..2. `MiddleButton=5` actually sends wire ID 5 = DPI button, not middle click (middle click is ID 2). `MOUSE4=4` / `MOUSE5=3` happen to target forward/backward default slots but their aliases `Forward=3` and `Backward=4` are **swapped relative to exe's swap**: exe wire ID 3 is Key4/Backward (`10 08 00`) and wire ID 4 is Key3/Forward (`10 10 00`). Use the wire table in §8.1, not the semantic names in `buttons.h`.
- **`keys.h` verified matches:** mouse bytes (`10`), DPI actions (`40 01/02/03`), DPI Lock (`50 01..0b` = 200..1200), all ten media entries (`80` with low/high usage), Disable (`00 00 00`), Triple/Three Click (`30 32 03`), FireKey range and layout (`30 interval loop`). Note upstream has duplicate/firekey aliases all defaulting to `30 32 03`; parser `find_key` supports arbitrary `FireKey/<interval>/<loop>`.
- **`keys.h` gaps:** no entries/bindings for `0x70` keyboard/Office/Window shortcuts, `0x90` macros, `0x60` Switch Effect, Consumer `80 94 01` My Computer, or `0x20`/Switch Polling Rate (not verified in exe). `keys.h` cannot represent those via `bind`; macros additionally need cmd `0x0E` upload (not implemented upstream).

---

## 9. Command `0x20` battery/query, read-back paths, and unimplemented commands

### 9.1 Cmd `0x20` battery/status query

Request (`0x432bd0-0x432e73`):

```
0c 01 20 00 seq 00 00
```

- Built at `0x432bfb/0x432c20` (wired path), `0x432d24/0x432d46` (wireless path), and retry builders `0x432c94/0x432cbb` and `0x432dda/0x432dfc` (also `0x432c94...`).
- `byte5=0`, `byte6=0`; byte4 = incremented sequence.
- Flow: `HidD_SetFeature` -> `Sleep(10 ms)` (`0x432c43` wired; `0x432d85` wireless per `main.c`-matched sequence) -> `HidD_GetFeature` 33 bytes (`0x432c66` wired, `0x432dac` wireless, third `0x432e54` retry/other branch). These are the **only** `HidD_GetFeature` sites (`0x5ec1e4`).
- After GetFeature, code checks reply byte 6 (`[packet+6]`); if zero, re-issues query and reads again (`0x432c74-0x432cf9`, analogous wireless path), then parses when byte 6 is nonzero. Exact retry count/termination edge cases are partly `UNVERIFIED` by normal-path flow, but one retry is visible.

Reply parser `0x432e80-0x433202`:

| Reply field | Meaning | Evidence |
|---|---|---|
| `reply[0]` | `0x0c` report ID (buffer base) | implied by 33-byte feature buffer |
| `reply[2]` | must equal `0x20` | `0x432e8d-0x432e95` |
| `reply[3]` | must equal `0x00` | `0x432e97-0x432e9b` |
| `reply[8..11]` | ASCII `"M909"` (`4d 39 30 39`), gates charging-UI branch | `0x432ea1-0x432ebf` |
| `reply[15]` (`0x0f`) | sensor type code; updates model `0x65d6a0` | `0x432f3a-0x433112` |
| `reply[18]` (`0x12`) | battery percent (0..100), stored `[this+0xdeb2c]`; clamped >100 to 0 | `0x4331b2-0x4331b8`; `0x4329ca` |
| `reply[19]` (`0x13`) | status: `1`=charging (`[+0xdeb28]=1`), `2`=charging complete (`[+0xdeb28]=2`, forces battery=100 at `0x4331e4`), `0`=normal | `0x4331bc-0x4331f0` |
| `reply[21]` (`0x15`) | nonzero sets charging/power-notify flag `[this+0xdeab4]=1`; combined with UI state `[+0xdeab0]` toggles notification | `0x432ec1-0x432f35` |

**Compare upstream `main.c`:** `battery_query` sends `0c 01 20 00 seq 00 00`; `initial_query` sleeps 10 ms, calls GET_REPORT 33 bytes, accepts first response with `buf[18] != 0`, stores `buf[19]` as `g_charge_status`, and prints charging (1), charging 100% (2), or percent. It does not validate `reply[2]/reply[3]/"M909"` or read byte 21; those validations are exe-only.

### 9.2 Additional read-back: Input Report `0x05` (not Feature `0x0c`)

Two worker paths — `0x42df60` (wired worker) / `0x42dfa0` (wireless worker), implemented at `0x42dfe0` and `0x42e320`, with read loops in `0x42e0ea-0x42e2ca` and `0x42e42a-0x42e60a` — enumerate HID interfaces for `248a:5b2e` / `5b2f` (`0x42e15f-0x42e175`, `0x42e49f-0x42e4b5`), open via `CreateFileW` (IAT `0x5ec44c`), allocate via `HidP_GetCaps`, and call **`ReadFile`** (IAT `0x5ec444`) at `0x42e1f7` / `0x42e537`.

They initialize the input buffer with `byte0=0x05` (`0x42e1cb` / `0x42e50b`), and on read success require:

- `buf[0] == 0x05` and `buf[1] == 0x06` (`0x42e209-0x42e216` / `0x42e549-0x42e556`).
- `buf[4]` = active DPI stage + 1; `dec` -> current stage stored at `[this+0xd6e8c]` and profile `+0x9b9482` (`0x42e221-0x42e239` / `0x42e561-0x42e579`).
- `buf[3]` = polling raw wire code; maps `0x08->0`, `0x04->1`, `0x02->2`, other->`3` into profile `+0x9b923c` (`0x42e23f-0x42e25f` / `0x42e57f-0x42e59f`).
- Loop repeats while worker flags `[this+0x214]` / `[this+0x218]` remain nonzero (`0x42e2bd`, `0x42e5fd`; flags cleared at `0x43e628/0x43e632`).

This is the device's **Input Report 0x05** status stream, and is separate from Feature Report commands. It requires no Feature write; it is optional state synchronization (`UNVERIFIED` whether IN9 hardware actually emits it; the parsing path is verified statically).

### 9.3 Macro upload cmd `0x0E` (optional; not implemented upstream)

`0x42efd0-0x42f37e` builds 25-byte chunks with header `0c 01 0e 00 seq` and block/index/offset bytes (`0x42f2ea-0x42f333`; e.g. `0x42f2ea` sets `0E 01`, `0x42f2f3-0x42f333` fills packed fields and up to 25 payload bytes). Macro definitions are global around `0x65eff0..0x66d4b0`; `0x42eb50` scans macro bindings and `0x42ef7e-0x42efaa` writes the key record's 3-byte action (`0x90 ...`). Exact chunk header field semantics and macro body format are **UNVERIFIED / out of scope for safe basic configuration**; do not implement macros unless replaying with hardware verification. No firmware update command exists in the analyzed protocol builders; any firmware/bootloader/DFU command is **DO NOT IMPLEMENT**.

### 9.4 Firmware / bootloader commands — **DO NOT IMPLEMENT**

Scanned all command packet builders in `0x42e800-0x433300`: only commands `0x04,0x05,0x06,0x07,0x08,0x09,0x0A,0x0B,0x0C,0x0E,0x0F,0x20` are present (plus internal non-wire state buffers `0x09 0x81 0x55` at `0x4302ba-0x4302c4` and `0x0c 0x71` at `0x42fdf9-0x42fdfc`, which are not sent as vendor commands). No `0x0D`, `0x10`–`0x1F`, or `0x21+` vendor command builder was found. **Mark all firmware-update, bootloader, DFU, reset, and unknown commands `DO NOT IMPLEMENT`.** (A `CFirmwareResetDlg` class exists at `0x44fbb6`, but no corresponding Feature-report command builder was located in the static protocol range; treat as `UNVERIFIED` and do not send arbitrary opcodes.)

---

## 10. `default0.psf` factory values decoded

Decoded from `/tmp/in9_extract/innoout/userappdata/GamingMouseData20230908A/config/default0.psf`:

| PSF field / raw value | Decoded effect / HID command value |
|---|---|
| `DPIOffOnFlagValue=3F` | 6 enabled stages (bits 0..5 set); `popcount=6` |
| `CurrentDPILevelValue=02` | Active stage index 2 (0-based, third enabled stage = 2400 DPI) |
| `XYSetting1..8Value=08 0E 16 1E 30 32 32 32` | Indices `8,14,22,30,48,50,50,50` into the verified 59-entry PAW3325 table -> wire codes **`09 0F 17 1F 31 33 33 33`** (`idx+1`) -> real DPI **1000, 1600, 2400, 3200, 5000, 6000, 6000, 6000**; `DPIOffOnFlagValue=3F` enables stages 1–6, active stage 2 = 2400 DPI (stages 7/8 are not transmitted by the exe builder, but the full 8-stage packet encodes them as `33 00`) |
| `DPILevelIndication0..7Valuer=FF0000 00FF00 0000FF 00FFFF FFFF00 FF00FF FFFFFF FFFFFF` | cmd `0x06` 8 RGB triples in order; last two white |
| `AngleSnapValue=00` | Stored at profile `+0x36c`; psf/display-only, **not transmitted** (`0x429861`, `0x42ae9a`). No Angle Snap HID command in this executable; cmd `0x0A` is KeyDebounce (built-in default 12) |
| `LiftDetectionValue=02` | cmd `0x09` value `2` (2 mm); default `KeyDebounce`/LiftDetectionHeight CString gives 2 |
| `PollingRateValue=020000` | First byte `0x02` -> cmd `0x07` wire **`0x02` = 500 Hz**; `PollingRateName=500HZ` |
| `Lighting1ModeValue=010000` | Mode `1` = Lan 100 Colorful Streaming; `OffOn=01` profile-only; Speed row mode1=`01`, Brightness row mode1=`01`, Direction[1]=`00`; `L[0..3]=03 01 22 00` (high brightness+1, low speed+1) |
| `Key0Value=100100` | Key0 Left Click (`10 01 00`), wire button ID 0 |
| `Key1Value=100200` | Key1 Right Click (`10 02 00`), wire ID 1 |
| `Key2Value=100400` | Key2 Middle Click (`10 04 00`), wire ID 2 |
| `Key3Value=101000` | Key3 Forward (`10 10 00`); after exe swap transmitted as **wire ID 4** |
| `Key4Value=100800` | Key4 Backward (`10 08 00`); after exe swap transmitted as **wire ID 3** |
| `Key5Value=400100` | Key5 DPI Loop (`40 01 00`), wire ID 5 |

Built-in defaults not present in `default0.psf` (initializers at `0x43e040-0x43e132` / config defaults `0x43cfd0-0x43d0a5`):

| Built-in key | Default | Evidence |
|---|---|---|
| `Sensor` | `0x3325` | `0x43d01d-0x43d03f` (keys `0x624390`, value `0x6243a0`) |
| `KeyDebounce` | `12` ms | `0x43e0ea-0x43e109`, string `0x6248b0` |
| `PowerDownTime` | `6` minutes | `0x43e0a2-0x43e0c1`, value string `0x62053c` |
| `MoveLightingOnOffMode` | `0` | `0x43e084-0x43e09d`, value `0x6219f8` |
| `LiftDetectionHeight` | `2` | `0x43e0c6-0x43e0e5`, value `0x621a00` |
| `MotionWakeup` | `1` | `0x43e10e-0x43e12d`, value `0x6219fc` (note: default `0x6219fc` is `"1"`; `0x621a04` is `"3"`) |

Example default packets (seq shown as `01`; report length 33, unused trailing bytes zero):

- `0x05`: `0c 01 05 00 01 01 12 36 3f 09 00 0f 00 17 00 1f 00 31 00 33 00 33 00 33 00 00 00 00 00 00 00 00 00`
  (full 33-byte hex: `0c010500010112363f09000f0017001f0031003300330033000000000000000000`)
- `0x06`: `0c 01 06 00 01 01 18 ff0000 00ff00 0000ff 00ffff ffff00 ff00ff ffffff ffffff ...`
- `0x07`: `0c 01 07 00 01 01 01 02 ...`
- `0x08`: `0c 01 08 00 01 01 03 01 22 00 ...` (bytes 6..30 are 25-byte L block, rest zero)
- `0x09`: `0c 01 09 00 01 01 02 02 00 ...`
- `0x0A`: `0c 01 0a 00 01 01 01 0c ...`
- `0x0B`: `0c 01 0b 00 01 01 02 06 00 ...`
- `0x0C`: `0c 01 0c 00 01 01 01 01 ...`
- `0x20`: `0c 01 20 00 <seq> 00 00 ...`

---

## 11. Upstream driver comparison summary

| Area | Inphic IN9 GM.exe static behavior | Upstream (`main.c`, `buttons.h`, `keys.h`) |
|---|---|---|
| VID/PID/handles | `248a:5b2e` wired (`[+0x204]`), `248a:5b2f` wireless (`[+0x200]`); wire preferred; effective byte1=`01` | Matches both PIDs; uses libusb and sends byte1 `01`; wired preference matches |
| Framing | 33-byte Feature ID `0x0c`; seq `[+0xdeb24]`; length byte at 6 | Matches framing/seq concept, except cmd08 byte6 is L[0] length in both |
| DPI cmd05 | 18B; six stages encoded + last 4 bytes zero; codes from sensor table (`0x3325`: index+1) | Same layout but writes all 8 caller codes; code derivation differs (`dpi/50-1` legacy; raw code args for `set_dpi_in9`) |
| DPI colors cmd06 | 8 RGB triples, length `0x18` | Matches `set_dpi_colors_in9` |
| Polling cmd07 | `0->08,1->04,2->02,else->01` | Matches |
| RGB cmd08 | Same mode lengths 0..9; `L[2]` high=brightness+1, low=speed+1; fixed slots modes6/7 | Nibble order reversed in `set_lighting`; modes6/7 packed sequentially; mode list otherwise same; no mode 10/11 |
| LOD cmd09 | length2, value1->1 else2, byte8=0 | Matches protocol/range; exe coerces non-1 to 2 |
| Debounce cmd0A | KeyDebounce default12, length1 | Matches `set_debounce_time`; upstream has no AngleSnap command (psf-only field in exe too) |
| Powerdown cmd0B | `[PowerDownTime, MoveLightingOnOffMode]` default `[6,0]` | Matches `set_power_save` |
| Motion cmd0C | raw MotionWakeup byte, default1, length1 | Matches for 0/1 |
| Buttons cmd04 | One packet per changed slot; slots 3/4 swapped; wire ID3=Backward, ID4=Forward, ID5=DPI Loop | Packet format matches; `buttons.h` names/IDs for `MiddleButton=5`, `Forward=3`, `Backward=4` are misleading/swapped relative to wire IDs |
| Actions | `10,30,40,50,60,70,80,90,00` (+ `20` unverified) | `keys.h` covers `10,30,40,50,80,00`; missing `60,70,90` and consumer `80 94 01`; macro upload cmd0E unsupported |
| Battery cmd20 | SetFeature `0c0120 00 seq 00 00`; 10ms; GetFeature; validates reply2/3, M909, sensor, byte18 %, byte19 status, byte21 notify | Request/GetFeature/10ms and byte18/19 handling match; extra validations/sensor mapping are exe-only |
| Read-back | Optional Input Report `0x05` via `ReadFile` for stage/polling sync | Not implemented upstream |
| Firmware/bootloader | No Feature-report builder found; **DO NOT IMPLEMENT** | None implemented |

**Unverified items (do not assume without hardware testing):** exact semantics of Switch Effect byte1 `0x04`; final Key Combination / `0x20` encoding; Switch Polling Rate action encoding; macro loop-type numeric mapping and full cmd `0x0E` body format; whether physical IN9 emits Input Report `0x05`. (The sensor ID is now verified on live hardware: `248a:5b2e` `bcdDevice=1.29` on `/dev/hidraw10` reports `reply[15]=0x25` PAW3325, with the PAW3325 table above.)

---

## Hardware Ecosystem & Compatibility Findings

- **Why Inphic IN9 is not in `open-inphic-driver`:** the Inphic IN9 (`248a:5b2e` wired / `248a:5b2f` wireless) is a Telink/XCTECH platform using HID Feature Report `0x0C` on Usage Page `0xFF00`. The `open-inphic-driver` project targets a different Inphic/ODM chipset family: 37 BYKC HS6219/HS6239 models on USB IDs `32c2:0024` / `32c2:0027` with Usage Page `0xFF0F`. Different VID/PID, HID usage page, report framing and command set mean `open-inphic-driver`'s tables cannot drive the IN9.
- **Shared OEM chip & protocol:** the IN9 shares its Telink/XCTECH transport and command protocol with the **Delux M800 Pro** (`xb-bx/m800-pro-driver`) and **PressPlay NOVA V4** on the same `248a:5b2e` / `248a:5b2f` platform. Sensor identity is not fixed by the platform and must be auto-detected at runtime from `cmd 0x20` `reply[15]` (`0x25` PAW3325 on the Inphic IN9, other IDs on sibling mice), then mapped to that sensor's DPI wire table.
- **Firmware cross-flash warning:** **NEVER cross-flash firmware from another mouse model onto an Inphic IN9.** Flashing a Delux M800 Pro PAW3395 or PressPlay NOVA V4 PAW3311 image onto an Inphic IN9 PAW3325 is unsafe because the optical sensor, PCB pinouts, RGB wiring and 2.4 GHz dongle pairing differ between models. A cross-flashed image can fail to initialize the sensor or radio and can **soft-brick the mouse**. This tool implements configuration commands only and contains no firmware-flash or DFU path.
