//! Verified Inphic IN9 HID protocol (33-byte Feature Report, Report ID `0x0c`).
//!
//! Every builder and parser in this module follows `IN9_PROTOCOL.md`, which is
//! a static-analysis specification of the vendor `Inphic IN9 GM.exe` tool.
//! Only commands that were observed in that binary are implemented here:
//! `0x04`, `0x05`, `0x06`, `0x07`, `0x08`, `0x09`, `0x0A`, `0x0B`, `0x0C`,
//! `0x0F` and `0x20`. Firmware, bootloader, DFU, macro upload (`0x0E`) and
//! macro binding (`0x90`) commands are intentionally absent.

use std::fmt;
use std::str::FromStr;

use crate::config::Config;

pub const REPORT_ID: u8 = 0x0c;
pub const PACKET_LEN: usize = 33;

pub const CMD_BUTTON: u8 = 0x04;
pub const CMD_DPI: u8 = 0x05;
pub const CMD_DPI_COLORS: u8 = 0x06;
pub const CMD_POLLING: u8 = 0x07;
pub const CMD_LIGHTING: u8 = 0x08;
pub const CMD_LOD: u8 = 0x09;
pub const CMD_DEBOUNCE: u8 = 0x0a;
pub const CMD_POWERDOWN: u8 = 0x0b;
pub const CMD_MOTION_WAKEUP: u8 = 0x0c;
pub const CMD_HANDSHAKE: u8 = 0x0f;
pub const CMD_BATTERY: u8 = 0x20;

pub const DPI_STAGE_COUNT: usize = 8;
pub const PAW3325_DPI_MIN: u16 = 200;
pub const PAW3325_DPI_MAX: u16 = 10_000;
pub const PAW3395_DPI_MIN: u16 = 50;
pub const PAW3395_DPI_MAX: u16 = 26_000;
pub const PAW3395_DPI_STEP: u16 = 50;
pub const DEBOUNCE_MAX_MS: u8 = 30;
pub const POWERDOWN_MIN_MINUTES: u8 = 3;
pub const POWERDOWN_MAX_MINUTES: u8 = 10;
pub const DEBOUNCE_DEFAULT_MS: u8 = 12;
pub const POWERDOWN_DEFAULT_MINUTES: u8 = 6;

// ---------------------------------------------------------------------------
// Formatting / framing helpers
// ---------------------------------------------------------------------------

/// Lowercase, space-free, 66-character hex dump of a 33-byte packet.
pub fn format_hex(pkt: &[u8; PACKET_LEN]) -> String {
    let mut s = String::with_capacity(PACKET_LEN * 2);
    for b in pkt {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Normal command framing: `0c 01 cmd 00 seq 01 len payload...`.
fn header(cmd: u8, seq: u8, len: u8) -> [u8; PACKET_LEN] {
    let mut p = [0u8; PACKET_LEN];
    p[0] = REPORT_ID;
    // IN9_PROTOCOL.md §1: effective protocol behaviour is payload[1] = 0x01 for
    // both wired (248a:5b2e) and wireless (248a:5b2f).
    p[1] = 0x01;
    p[2] = cmd;
    p[3] = 0x00;
    p[4] = seq;
    p[5] = 0x01;
    p[6] = len;
    p
}

/// Sequence-byte generator cycling through `1..=255` (never emits `0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seq(u8);

impl Default for Seq {
    fn default() -> Self {
        Self(1)
    }
}

impl Seq {
    /// Returns the current sequence byte and advances, wrapping `255 -> 1`.
    pub fn next(&mut self) -> u8 {
        let current = self.0;
        self.0 = if self.0 == 255 { 1 } else { self.0 + 1 };
        current
    }
}

// ---------------------------------------------------------------------------
// Handshake and battery query
// ---------------------------------------------------------------------------

/// Handshake `0x0F`: `0c 01 0f 00 seq 01 01 ff ...` (IN9_PROTOCOL.md §1).
pub fn build_handshake(seq: u8) -> [u8; PACKET_LEN] {
    let mut p = header(CMD_HANDSHAKE, seq, 1);
    p[7] = 0xff;
    p
}

/// Battery/status query `0x20`: `0c 01 20 00 seq 00 00 ...` (IN9_PROTOCOL.md §9.1).
pub fn build_battery_query(seq: u8) -> [u8; PACKET_LEN] {
    let mut p = [0u8; PACKET_LEN];
    p[0] = REPORT_ID;
    p[1] = 0x01;
    p[2] = CMD_BATTERY;
    p[3] = 0x00;
    p[4] = seq;
    p[5] = 0x00;
    p[6] = 0x00;
    p
}

/// Sensor chip name from `reply[15]` (mapped via the exe table at `0x432f3a`).
pub fn sensor_name(sensor_id: u8) -> &'static str {
    match sensor_id {
        0x04 => "PAW3104",
        0x12 => "PAW3212",
        0x25 => "PAW3325",
        0x27 => "PAW3327",
        0x35 => "PAW3335",
        0x60 => "PAW3360",
        0x70 => "PAW3370",
        0x89 => "PAW3389",
        0x95 => "PAW3395",
        0x99 => "PAW3399",
        _ => "Unknown",
    }
}

/// Human readable sensor label, e.g. `PAW3395 (0x95)`.
pub fn sensor_label(sensor_id: u8) -> String {
    let name = sensor_name(sensor_id);
    if name == "Unknown" {
        format!("Unknown sensor (0x{sensor_id:02X})")
    } else {
        format!("{name} (0x{sensor_id:02X})")
    }
}

/// Verified PAW3325 DPI table from `Inphic IN9 GM.exe` VA `0x40887b..0x4089be`.
///
/// Index `i` (0..=58) uses wire code `i + 1` (1..=59, `0x01..=0x3b`):
/// - indices 0..=48: `(i + 2) * 100` DPI, i.e. 200..=5000 in 100-DPI steps
/// - indices 49..=58: 5500, 6000, 6400, 7000, 7500, 8000, 8500, 9000, 9500, 10000
pub const PAW3325_DPI_TABLE: [u16; 59] = [
    200, 300, 400, 500, 600, 700, 800, 900, 1000,
    1100, 1200, 1300, 1400, 1500, 1600, 1700, 1800, 1900, 2000,
    2100, 2200, 2300, 2400, 2500, 2600, 2700, 2800, 2900, 3000,
    3100, 3200, 3300, 3400, 3500, 3600, 3700, 3800, 3900, 4000,
    4100, 4200, 4300, 4400, 4500, 4600, 4700, 4800, 4900, 5000,
    5500, 6000, 6400, 7000, 7500, 8000, 8500, 9000, 9500, 10000,
];

/// Optical sensor families with known IN9 DPI encoding.
///
/// The Inphic IN9 reports `0x25` (PAW3325), which matches the vendor exe's
/// default `0x3325` profile and is the default here. `0x95` (PAW3395) uses the
/// identity formula `wire_code = dpi / 50 - 1`. Unknown IDs fall back to the
/// PAW3325 table so the default IN9 profile keeps working.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SensorKind {
    Paw3325,
    Paw3395,
    Other(u8),
}

impl Default for SensorKind {
    fn default() -> Self {
        Self::Paw3325
    }
}

impl SensorKind {
    pub const PAW3325_ID: u8 = 0x25;
    pub const PAW3395_ID: u8 = 0x95;

    pub fn from_id(id: u8) -> Self {
        match id {
            Self::PAW3325_ID => Self::Paw3325,
            Self::PAW3395_ID => Self::Paw3395,
            other => Self::Other(other),
        }
    }

    pub fn id(self) -> u8 {
        match self {
            Self::Paw3325 => Self::PAW3325_ID,
            Self::Paw3395 => Self::PAW3395_ID,
            Self::Other(id) => id,
        }
    }

    /// `Other(id)` uses the PAW3325 table as a conservative fallback.
    pub fn uses_paw3325_table(self) -> bool {
        !matches!(self, Self::Paw3395)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Paw3325 => "PAW3325",
            Self::Paw3395 => "PAW3395",
            Self::Other(id) => sensor_name(id),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Paw3325 | Self::Paw3395 => {
                format!("{} (0x{:02X})", self.name(), self.id())
            }
            Self::Other(id) => sensor_label(id),
        }
    }

    pub fn min_dpi(self) -> u16 {
        if self.uses_paw3325_table() {
            PAW3325_DPI_MIN
        } else {
            PAW3395_DPI_MIN
        }
    }

    pub fn max_dpi(self) -> u16 {
        if self.uses_paw3325_table() {
            PAW3325_DPI_MAX
        } else {
            PAW3395_DPI_MAX
        }
    }

    /// Every valid DPI value for this sensor (59 entries for PAW3325,
    /// 520 entries for PAW3395).
    #[allow(dead_code)] // public helper used by tests / GUI tooling
    pub fn valid_dpi_steps(self) -> Vec<u16> {
        if self.uses_paw3325_table() {
            PAW3325_DPI_TABLE.to_vec()
        } else {
            (PAW3395_DPI_MIN..=PAW3395_DPI_MAX)
                .step_by(PAW3395_DPI_STEP as usize)
                .collect()
        }
    }

    pub fn is_valid_dpi(self, dpi: u16) -> bool {
        if self.uses_paw3325_table() {
            PAW3325_DPI_TABLE.binary_search(&dpi).is_ok()
        } else {
            (PAW3395_DPI_MIN..=PAW3395_DPI_MAX).contains(&dpi)
                && dpi % PAW3395_DPI_STEP == 0
        }
    }

    pub fn validate_dpi(self, dpi: u16) -> Result<(), String> {
        if self.is_valid_dpi(dpi) {
            return Ok(());
        }
        if self.uses_paw3325_table() {
            let label = match self {
                Self::Other(id) => format!("{} (PAW3325 fallback)", sensor_label(id)),
                other => other.label(),
            };
            Err(format!(
                "DPI {dpi} is invalid for {label}: expected 200..=5000 in steps of 100, then 5500, 6000, 6400, 7000, 7500, 8000, 8500, 9000, 9500 or 10000"
            ))
        } else {
            Err(format!(
                "DPI {dpi} is invalid for {}: expected 50..=26000 in steps of 50",
                self.label()
            ))
        }
    }

    /// Encodes a DPI value to the 16-bit wire code for cmd `0x05`.
    ///
    /// - PAW3325 (and `Other` fallback): `wire_code = table_index + 1` (1..=59).
    /// - PAW3395: identity formula `wire_code = dpi / 50 - 1` (0..=519).
    pub fn dpi_to_wire_code(self, dpi: u16) -> Result<u16, String> {
        self.validate_dpi(dpi)?;
        if self.uses_paw3325_table() {
            let idx = PAW3325_DPI_TABLE
                .binary_search(&dpi)
                .expect("validated PAW3325 entry");
            Ok((idx + 1) as u16)
        } else {
            Ok(dpi / PAW3395_DPI_STEP - 1)
        }
    }

    /// Decodes a 16-bit cmd `0x05` wire code back to DPI.
    #[allow(dead_code)] // inverse helper used by tests and future read-back support
    pub fn wire_code_to_dpi(self, code: u16) -> Option<u16> {
        if self.uses_paw3325_table() {
            let max_code = PAW3325_DPI_TABLE.len() as u16;
            if (1..=max_code).contains(&code) {
                Some(PAW3325_DPI_TABLE[(code - 1) as usize])
            } else {
                None
            }
        } else if code <= PAW3395_DPI_MAX / PAW3395_DPI_STEP - 1 {
            Some((code + 1) * PAW3395_DPI_STEP)
        } else {
            None
        }
    }

    pub fn encode_dpi(self, dpi: u16) -> Result<u16, String> {
        self.dpi_to_wire_code(dpi)
    }

    #[allow(dead_code)] // inverse helper used by tests and future read-back support
    pub fn decode_dpi(self, code: u16) -> Option<u16> {
        self.wire_code_to_dpi(code)
    }

    /// Snaps an arbitrary DPI value to the nearest valid entry for this sensor.
    pub fn snap_dpi(self, dpi: u16) -> u16 {
        if self.uses_paw3325_table() {
            let clamped = dpi.clamp(PAW3325_DPI_MIN, PAW3325_DPI_MAX);
            *PAW3325_DPI_TABLE
                .iter()
                .min_by_key(|&&v| ((i32::from(v) - i32::from(clamped)).abs(), v))
                .expect("PAW3325 table is non-empty")
        } else {
            let clamped = i32::from(dpi.clamp(PAW3395_DPI_MIN, PAW3395_DPI_MAX));
            let rounded = ((clamped + 25) / 50) * 50;
            rounded.clamp(
                i32::from(PAW3395_DPI_MIN),
                i32::from(PAW3395_DPI_MAX),
            ) as u16
        }
    }
}

impl fmt::Display for SensorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Paw3325 => f.write_str("paw3325"),
            Self::Paw3395 => f.write_str("paw3395"),
            Self::Other(id) => write!(f, "unknown(0x{id:02X})"),
        }
    }
}

impl FromStr for SensorKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let norm: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| !matches!(c, '-' | '_' | ' '))
            .collect();
        match norm.as_str() {
            "paw3325" | "3325" | "0x25" => Ok(Self::Paw3325),
            "paw3395" | "3395" | "0x95" => Ok(Self::Paw3395),
            _ => Err(format!(
                "invalid sensor '{s}' (expected paw3325 or paw3395)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargingState {
    /// `reply[19] == 0`
    Normal,
    /// `reply[19] == 1`
    Charging,
    /// `reply[19] == 2` (charging complete, firmware forces battery to 100 %)
    Complete,
    Other(u8),
}

impl ChargingState {
    pub fn from_byte(b: u8) -> Self {
        match b {
            0 => Self::Normal,
            1 => Self::Charging,
            2 => Self::Complete,
            other => Self::Other(other),
        }
    }

    pub fn is_charging(self) -> bool {
        matches!(self, Self::Charging | Self::Complete)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Not charging",
            Self::Charging => "Charging",
            Self::Complete => "Charged",
            Self::Other(_) => "Unknown",
        }
    }
}

/// Parsed battery/status reply (`cmd 0x20`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryInfo {
    pub sensor_id: u8,
    pub battery_pct: u8,
    pub charging: ChargingState,
    /// `reply[8..=11] == "M909"` (bytes 8, 9, 10, 11) and `reply[21] != 0`
    /// (charging/power-notify gate).
    pub m909_flag: bool,
    /// Raw `reply[19]` status byte.
    pub status_byte: u8,
}

impl BatteryInfo {
    pub fn sensor_name(&self) -> &'static str {
        sensor_name(self.sensor_id)
    }

    pub fn sensor_label(&self) -> String {
        sensor_label(self.sensor_id)
    }
}

/// Parses a 33-byte `cmd 0x20` reply (IN9_PROTOCOL.md §9.1).
///
/// - `reply[2]` must be `0x20`, `reply[3]` must be `0x00`.
/// - `reply[15]` = sensor type code.
/// - `reply[18]` = battery percent (`> 100` is clamped to `0`, as in the exe).
/// - `reply[19]` = charging state; state `2` (charging complete) forces 100 %.
/// - `reply[8..=11] == "M909"` (4 bytes: `4d 39 30 39`) and `reply[21] != 0`
///   set `m909_flag`.
pub fn parse_battery_reply(reply: &[u8; PACKET_LEN]) -> Result<BatteryInfo, String> {
    if reply[2] != CMD_BATTERY {
        return Err(format!(
            "not a battery reply: command byte is 0x{:02x}, expected 0x20",
            reply[2]
        ));
    }
    if reply[3] != 0x00 {
        return Err(format!(
            "invalid battery reply: byte 3 is 0x{:02x}, expected 0x00",
            reply[3]
        ));
    }

    let sensor_id = reply[15];
    let mut battery_pct = if reply[18] > 100 { 0 } else { reply[18] };
    let status_byte = reply[19];
    let charging = ChargingState::from_byte(status_byte);
    if charging == ChargingState::Complete {
        battery_pct = 100;
    }
    // "M909" occupies reply[8..=11] (4 bytes: 4d 39 30 39) and reply[21] != 0.
    let m909_flag = &reply[8..12] == b"M909" && reply[21] != 0;

    Ok(BatteryInfo {
        sensor_id,
        battery_pct,
        charging,
        m909_flag,
        status_byte,
    })
}

// ---------------------------------------------------------------------------
// Polling rate (cmd 0x07)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub enum PollingRate {
    Hz125,
    Hz250,
    Hz500,
    Hz1000,
}

impl PollingRate {
    pub const ALL: [PollingRate; 4] = [Self::Hz125, Self::Hz250, Self::Hz500, Self::Hz1000];

    pub fn hz(self) -> u16 {
        match self {
            Self::Hz125 => 125,
            Self::Hz250 => 250,
            Self::Hz500 => 500,
            Self::Hz1000 => 1000,
        }
    }

    /// Wire code for cmd `0x07` (IN9_PROTOCOL.md §5): 0x08, 0x04, 0x02, 0x01.
    pub fn wire_code(self) -> u8 {
        match self {
            Self::Hz125 => 0x08,
            Self::Hz250 => 0x04,
            Self::Hz500 => 0x02,
            Self::Hz1000 => 0x01,
        }
    }

    pub fn from_hz(hz: u16) -> Option<Self> {
        match hz {
            125 => Some(Self::Hz125),
            250 => Some(Self::Hz250),
            500 => Some(Self::Hz500),
            1000 => Some(Self::Hz1000),
            _ => None,
        }
    }

    pub fn from_wire_code(code: u8) -> Option<Self> {
        match code {
            0x08 => Some(Self::Hz125),
            0x04 => Some(Self::Hz250),
            0x02 => Some(Self::Hz500),
            0x01 => Some(Self::Hz1000),
            _ => None,
        }
    }
}

impl fmt::Display for PollingRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} Hz", self.hz())
    }
}

impl FromStr for PollingRate {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let norm: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let digits = norm.strip_suffix("hz").unwrap_or(&norm);
        let hz: u16 = digits
            .parse()
            .map_err(|_| format!("invalid polling rate '{s}' (expected 125, 250, 500 or 1000)"))?;
        Self::from_hz(hz).ok_or_else(|| {
            format!("invalid polling rate '{s}' (expected 125, 250, 500 or 1000)")
        })
    }
}

impl From<PollingRate> for u16 {
    fn from(r: PollingRate) -> Self {
        r.hz()
    }
}

impl TryFrom<u16> for PollingRate {
    type Error = String;

    fn try_from(hz: u16) -> Result<Self, Self::Error> {
        Self::from_hz(hz).ok_or_else(|| format!("invalid polling rate {hz} Hz"))
    }
}

/// Polling rate `0x07`: `0c 01 07 00 seq 01 01 <code>`.
pub fn build_polling_packet(seq: u8, rate: PollingRate) -> [u8; PACKET_LEN] {
    let mut p = header(CMD_POLLING, seq, 1);
    p[7] = rate.wire_code();
    p
}

// ---------------------------------------------------------------------------
// RGB color helper
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Rgb = Rgb::new(0, 0, 0);
    pub const WHITE: Rgb = Rgb::new(255, 255, 255);
    pub const BLUE: Rgb = Rgb::new(0x3b, 0x82, 0xf6);

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn to_array(self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }

    pub fn from_array(a: [u8; 3]) -> Self {
        Self::new(a[0], a[1], a[2])
    }

    /// `#RRGGBB` (uppercase).
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

impl FromStr for Rgb {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let t = s.trim().trim_start_matches('#');
        let hex = |part: &str| {
            u8::from_str_radix(part, 16)
                .map_err(|_| format!("invalid color '{s}' (expected RRGGBB or #RRGGBB)"))
        };
        match t.len() {
            6 => Ok(Self::new(hex(&t[0..2])?, hex(&t[2..4])?, hex(&t[4..6])?)),
            3 => {
                let r = hex(&t[0..1])?;
                let g = hex(&t[1..2])?;
                let b = hex(&t[2..3])?;
                Ok(Self::new(r * 17, g * 17, b * 17))
            }
            _ => Err(format!(
                "invalid color '{s}' (expected RRGGBB or #RRGGBB)"
            )),
        }
    }
}

impl From<Rgb> for String {
    fn from(c: Rgb) -> Self {
        c.to_hex()
    }
}

impl TryFrom<String> for Rgb {
    type Error = String;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

// ---------------------------------------------------------------------------
// DPI stages (cmd 0x05) and DPI colors (cmd 0x06)
// ---------------------------------------------------------------------------

/// Bitmask of enabled stages (`bit i` = stage `i`, `i` in `0..8`).
pub fn stage_mask(enabled: &[bool; DPI_STAGE_COUNT]) -> u8 {
    let mut mask = 0u8;
    for (i, on) in enabled.iter().enumerate() {
        if *on {
            mask |= 1 << i;
        }
    }
    mask
}

/// DPI stages `0x05`:
/// `0c 01 05 00 seq 01 12 <((active+1)<<4)|popcount(mask)> <mask> <8 x u16 LE code> 00 00 00 00 00 00 00 00`.
///
/// All eight stages are encoded using `sensor`'s DPI table (PAW3325 wire code
/// `table_index + 1`, or PAW3395 `dpi/50 - 1`); trailing bytes 25..33 stay zero.
pub fn build_dpi_packet(
    seq: u8,
    stages: &[u16; DPI_STAGE_COUNT],
    enabled: &[bool; DPI_STAGE_COUNT],
    active_stage: u8,
    sensor: SensorKind,
) -> Result<[u8; PACKET_LEN], String> {
    if active_stage as usize >= DPI_STAGE_COUNT {
        return Err(format!(
            "active DPI stage {active_stage} out of range (expected 0..=7)"
        ));
    }
    let mask = stage_mask(enabled);
    let mut p = header(CMD_DPI, seq, 18);
    p[7] = ((active_stage + 1) << 4) | (mask.count_ones() as u8 & 0x0f);
    p[8] = mask;
    for (i, dpi) in stages.iter().enumerate() {
        let code = sensor
            .encode_dpi(*dpi)
            .map_err(|e| format!("stage {}: {e}", i + 1))?;
        p[9 + i * 2] = (code & 0xff) as u8;
        p[10 + i * 2] = (code >> 8) as u8;
    }
    Ok(p)
}

/// DPI indicator colors `0x06`: `0c 01 06 00 seq 01 18 <8 x R G B>`.
pub fn build_dpi_colors_packet(seq: u8, colors: &[Rgb; DPI_STAGE_COUNT]) -> [u8; PACKET_LEN] {
    let mut p = header(CMD_DPI_COLORS, seq, 24);
    for (i, c) in colors.iter().enumerate() {
        let base = 7 + i * 3;
        p[base] = c.r;
        p[base + 1] = c.g;
        p[base + 2] = c.b;
    }
    p
}

// ---------------------------------------------------------------------------
// RGB lighting (cmd 0x08)
// ---------------------------------------------------------------------------

/// The ten lighting modes understood by IN9 firmware (Lan IDs 100..111 minus
/// the two modes "Tail"/"Tailing" that the IN9 popup does not list).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum LightingMode {
    Off,
    ColorfulStreaming,
    Breathing,
    Steady,
    Neon,
    Snake,
    ColorfulSteady,
    Flicker,
    StarsTwinkle,
    Wave,
}

impl LightingMode {
    pub const ALL: [LightingMode; 10] = [
        Self::Off,
        Self::ColorfulStreaming,
        Self::Breathing,
        Self::Steady,
        Self::Neon,
        Self::Snake,
        Self::ColorfulSteady,
        Self::Flicker,
        Self::StarsTwinkle,
        Self::Wave,
    ];

    /// Mode byte `L[1]` (0..=9).
    pub fn code(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::ColorfulStreaming => 1,
            Self::Breathing => 2,
            Self::Steady => 3,
            Self::Neon => 4,
            Self::Snake => 5,
            Self::ColorfulSteady => 6,
            Self::Flicker => 7,
            Self::StarsTwinkle => 8,
            Self::Wave => 9,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.code() == code)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::ColorfulStreaming => "Colorful Streaming",
            Self::Breathing => "Breathing",
            Self::Steady => "Steady",
            Self::Neon => "Neon",
            Self::Snake => "Snake",
            Self::ColorfulSteady => "Colorful Steady",
            Self::Flicker => "Flicker",
            Self::StarsTwinkle => "Stars Twinkle",
            Self::Wave => "Wave",
        }
    }

    /// Canonical TOML / CLI name.
    pub fn canonical(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::ColorfulStreaming => "colorful_streaming",
            Self::Breathing => "breathing",
            Self::Steady => "steady",
            Self::Neon => "neon",
            Self::Snake => "snake",
            Self::ColorfulSteady => "colorful_steady",
            Self::Flicker => "flicker",
            Self::StarsTwinkle => "stars_twinkle",
            Self::Wave => "wave",
        }
    }

    /// Whether the mode takes user-selectable RGB colors.
    pub fn uses_colors(self) -> bool {
        matches!(
            self,
            Self::Breathing | Self::Steady | Self::ColorfulSteady | Self::Flicker
        )
    }

    /// Number of color slots for modes with a fixed slot count, `None` for
    /// modes without colors, and `Some(7)` max for Breathing (1..=7 dynamic).
    pub fn max_colors(self) -> Option<usize> {
        match self {
            Self::Breathing => Some(7),
            Self::Steady => Some(1),
            Self::ColorfulSteady => Some(7),
            Self::Flicker => Some(2),
            _ => None,
        }
    }

    pub fn supports_direction(self) -> bool {
        self == Self::ColorfulStreaming
    }
}

impl fmt::Display for LightingMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.canonical())
    }
}

impl FromStr for LightingMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let norm: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c == ' ' || c == '-' { '_' } else { c })
            .collect();
        let norm = norm.trim_matches('_');
        let mode = match norm {
            "off" | "none" | "0" => Self::Off,
            "colorful_streaming" | "streaming" | "rainbow_streaming" | "1" => Self::ColorfulStreaming,
            "breathing" | "breath" | "2" => Self::Breathing,
            "steady" | "fixed" | "constant" | "3" => Self::Steady,
            "neon" | "4" => Self::Neon,
            "snake" | "5" => Self::Snake,
            "colorful_steady" | "rainbow_steady" | "colorful_fixed" | "6" => Self::ColorfulSteady,
            "flicker" | "7" => Self::Flicker,
            "stars_twinkle" | "star_twinkle" | "stars" | "twinkle" | "8" => Self::StarsTwinkle,
            "wave" | "9" => Self::Wave,
            _ => {
                return Err(format!(
                    "unknown lighting mode '{s}' (expected off, colorful_streaming, breathing, steady, neon, snake, colorful_steady, flicker, stars_twinkle or wave)"
                ))
            }
        };
        Ok(mode)
    }
}

impl From<LightingMode> for String {
    fn from(m: LightingMode) -> Self {
        m.canonical().to_string()
    }
}

impl TryFrom<String> for LightingMode {
    type Error = String;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// Builds the 25-byte `L` block (packet bytes 6..=30) and places it in the packet.
///
/// `L[0]` = effect-data length, `L[1]` = mode, and
/// `L[2] = ((brightness + 1) << 4) | ((speed + 1) & 0x0f)` (high nibble =
/// brightness + 1, low nibble = speed + 1) per IN9_PROTOCOL.md §6.
///
/// `colors` is interpreted per mode:
/// - Off / Colorful Streaming / Neon / Snake / Stars Twinkle / Wave: ignored
/// - Breathing: 1..=7 colors
/// - Steady: exactly 1 color
/// - Colorful Steady: 1..=7 colors (missing slots stay `00 00 00`)
/// - Flicker: exactly 2 colors
pub fn build_lighting_packet(
    seq: u8,
    mode: LightingMode,
    brightness: u8,
    speed: u8,
    direction: u8,
    colors: &[Rgb],
) -> Result<[u8; PACKET_LEN], String> {
    if brightness > 3 {
        return Err(format!("brightness {brightness} out of range (0..=3)"));
    }
    if speed > 3 {
        return Err(format!("speed {speed} out of range (0..=3)"));
    }
    if direction > 1 {
        return Err(format!("direction {direction} out of range (0 or 1)"));
    }

    let mut l = [0u8; 25];
    l[1] = mode.code();
    l[2] = ((brightness + 1) << 4) | ((speed + 1) & 0x0f);

    match mode {
        LightingMode::Off
        | LightingMode::Neon
        | LightingMode::Snake
        | LightingMode::StarsTwinkle
        | LightingMode::Wave => {
            l[0] = 2;
        }
        LightingMode::ColorfulStreaming => {
            l[0] = 3;
            l[3] = direction;
        }
        LightingMode::Breathing => {
            let n = colors.len();
            if !(1..=7).contains(&n) {
                return Err(format!(
                    "breathing mode needs 1..=7 colors, got {n}"
                ));
            }
            l[0] = (3 * (n + 1)) as u8;
            l[3] = n as u8;
            for (i, c) in colors.iter().enumerate() {
                l[4 + i * 3] = c.r;
                l[5 + i * 3] = c.g;
                l[6 + i * 3] = c.b;
            }
        }
        LightingMode::Steady => {
            if colors.len() != 1 {
                return Err(format!("steady mode needs exactly 1 color, got {}", colors.len()));
            }
            l[0] = 5;
            l[3] = colors[0].r;
            l[4] = colors[0].g;
            l[5] = colors[0].b;
        }
        LightingMode::ColorfulSteady => {
            let n = colors.len();
            if !(1..=7).contains(&n) {
                return Err(format!(
                    "colorful steady mode needs 1..=7 colors, got {n}"
                ));
            }
            l[0] = 23;
            for (i, c) in colors.iter().enumerate() {
                l[3 + i * 3] = c.r;
                l[4 + i * 3] = c.g;
                l[5 + i * 3] = c.b;
            }
        }
        LightingMode::Flicker => {
            if colors.len() != 2 {
                return Err(format!("flicker mode needs exactly 2 colors, got {}", colors.len()));
            }
            l[0] = 8;
            l[3] = colors[0].r;
            l[4] = colors[0].g;
            l[5] = colors[0].b;
            l[6] = colors[1].r;
            l[7] = colors[1].g;
            l[8] = colors[1].b;
        }
    }

    // Cmd 0x08 exception: bytes 0..5 = 0c 01 08 00 seq 01, then the 25-byte
    // L block at bytes 6..=30 (byte 6 is L[0] = effect-data length).
    let mut p = [0u8; PACKET_LEN];
    p[0] = REPORT_ID;
    p[1] = 0x01;
    p[2] = CMD_LIGHTING;
    p[3] = 0x00;
    p[4] = seq;
    p[5] = 0x01;
    p[6..31].copy_from_slice(&l);
    Ok(p)
}

// ---------------------------------------------------------------------------
// LOD, debounce, power-down, motion wake-up (cmd 0x09..0x0C)
// ---------------------------------------------------------------------------

/// LOD height `0x09`: `0c 01 09 00 seq 01 02 <1|2> 00`.
pub fn build_lod_packet(seq: u8, lod_mm: u8) -> Result<[u8; PACKET_LEN], String> {
    if lod_mm != 1 && lod_mm != 2 {
        return Err(format!("LOD height {lod_mm} mm is invalid (expected 1 or 2)"));
    }
    let mut p = header(CMD_LOD, seq, 2);
    p[7] = lod_mm;
    p[8] = 0x00;
    Ok(p)
}

/// Debounce time `0x0A`: `0c 01 0a 00 seq 01 01 <ms>` (0..=30 ms).
///
/// Note: `0x0A` is Key Debounce, *not* Angle Snap. IN9 firmware has no HID
/// command for Angle Snap (it is psf-only in the vendor tool).
pub fn build_debounce_packet(seq: u8, debounce_ms: u8) -> Result<[u8; PACKET_LEN], String> {
    if debounce_ms > DEBOUNCE_MAX_MS {
        return Err(format!(
            "debounce time {debounce_ms} ms out of range (0..={DEBOUNCE_MAX_MS})"
        ));
    }
    let mut p = header(CMD_DEBOUNCE, seq, 1);
    p[7] = debounce_ms;
    Ok(p)
}

/// Power-down timer + lights-off-on-move `0x0B`:
/// `0c 01 0b 00 seq 01 02 <powerdown_min 3..=10> <light_off 0|1>`.
pub fn build_powerdown_packet(
    seq: u8,
    powerdown_min: u8,
    lights_off_on_move: bool,
) -> Result<[u8; PACKET_LEN], String> {
    if !(POWERDOWN_MIN_MINUTES..=POWERDOWN_MAX_MINUTES).contains(&powerdown_min) {
        return Err(format!(
            "power-down time {powerdown_min} min out of range ({POWERDOWN_MIN_MINUTES}..={POWERDOWN_MAX_MINUTES})"
        ));
    }
    let mut p = header(CMD_POWERDOWN, seq, 2);
    p[7] = powerdown_min;
    p[8] = u8::from(lights_off_on_move);
    Ok(p)
}

/// Motion wake-up `0x0C`: `0c 01 0c 00 seq 01 01 <0|1>`.
pub fn build_motion_wakeup_packet(seq: u8, enabled: bool) -> [u8; PACKET_LEN] {
    let mut p = header(CMD_MOTION_WAKEUP, seq, 1);
    p[7] = u8::from(enabled);
    p
}

// ---------------------------------------------------------------------------
// Button bindings (cmd 0x04) and action codes
// ---------------------------------------------------------------------------

/// Transmitted wire button IDs (IN9_PROTOCOL.md §8.1). The vendor exe swaps
/// profile slots 3/4 when sending, so wire ID 3 = Backward and ID 4 = Forward.
pub const BUTTON_LEFT: u8 = 0;
pub const BUTTON_RIGHT: u8 = 1;
pub const BUTTON_MIDDLE: u8 = 2;
pub const BUTTON_BACKWARD: u8 = 3;
pub const BUTTON_FORWARD: u8 = 4;
pub const BUTTON_DPI: u8 = 5;
pub const BUTTON_COUNT: usize = 6;

pub fn button_name(wire_id: u8) -> &'static str {
    match wire_id {
        BUTTON_LEFT => "Left",
        BUTTON_RIGHT => "Right",
        BUTTON_MIDDLE => "Middle",
        BUTTON_BACKWARD => "Backward",
        BUTTON_FORWARD => "Forward",
        BUTTON_DPI => "DPI",
        _ => "?",
    }
}

/// Button binding `0x04`:
/// `0c 01 04 00 seq 01 04 <button_id 0..5> <action0> <action1> <action2>`.
pub fn build_button_packet(
    seq: u8,
    wire_id: u8,
    action: ButtonAction,
) -> Result<[u8; PACKET_LEN], String> {
    if wire_id as usize >= BUTTON_COUNT {
        return Err(format!(
            "button id {wire_id} out of range (expected 0..=5)"
        ));
    }
    let code = action.action_code()?;
    let mut p = header(CMD_BUTTON, seq, 4);
    p[7] = wire_id;
    p[8] = code[0];
    p[9] = code[1];
    p[10] = code[2];
    Ok(p)
}

/// HID Consumer Page (0x0C) actions (`80 <usage_lo> <usage_hi>`), verified
/// from the vendor exe's multimedia popup table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaAction {
    Select,
    Prev,
    Next,
    Stop,
    PlayPause,
    Mute,
    VolumeUp,
    VolumeDown,
    Mail,
    Calculator,
}

impl MediaAction {
    pub const ALL: [MediaAction; 10] = [
        Self::Next,
        Self::Prev,
        Self::PlayPause,
        Self::Stop,
        Self::Mute,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::Select,
        Self::Mail,
        Self::Calculator,
    ];

    pub fn code(self) -> [u8; 3] {
        match self {
            Self::Select => [0x80, 0x83, 0x01],
            Self::Prev => [0x80, 0xb6, 0x00],
            Self::Next => [0x80, 0xb5, 0x00],
            Self::Stop => [0x80, 0xb7, 0x00],
            Self::PlayPause => [0x80, 0xcd, 0x00],
            Self::Mute => [0x80, 0xe2, 0x00],
            Self::VolumeUp => [0x80, 0xe9, 0x00],
            Self::VolumeDown => [0x80, 0xea, 0x00],
            Self::Mail => [0x80, 0x8a, 0x01],
            Self::Calculator => [0x80, 0x92, 0x01],
        }
    }

    pub fn canonical(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Prev => "prev",
            Self::Next => "next",
            Self::Stop => "stop",
            Self::PlayPause => "play_pause",
            Self::Mute => "mute",
            Self::VolumeUp => "volume_up",
            Self::VolumeDown => "volume_down",
            Self::Mail => "mail",
            Self::Calculator => "calculator",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Prev => "Previous Track",
            Self::Next => "Next Track",
            Self::Stop => "Stop",
            Self::PlayPause => "Play / Pause",
            Self::Mute => "Mute",
            Self::VolumeUp => "Volume Up",
            Self::VolumeDown => "Volume Down",
            Self::Mail => "Mail",
            Self::Calculator => "Calculator",
        }
    }
}

impl fmt::Display for MediaAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.canonical())
    }
}

impl FromStr for MediaAction {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let norm = s
            .trim()
            .to_ascii_lowercase()
            .replace(' ', "_")
            .replace("volume-", "volume_down")
            .replace("vol-", "vol_down")
            .replace("volume+", "volume_up")
            .replace("vol+", "vol_up")
            .replace('-', "_");
        match norm.as_str() {
            "select" => Ok(Self::Select),
            "prev" | "previous" | "previous_track" => Ok(Self::Prev),
            "next" | "next_track" => Ok(Self::Next),
            "stop" => Ok(Self::Stop),
            "play_pause" | "playpause" | "play" => Ok(Self::PlayPause),
            "mute" => Ok(Self::Mute),
            "volume_up" | "vol_up" | "volume" => Ok(Self::VolumeUp),
            "volume_down" | "vol_down" | "vol" => Ok(Self::VolumeDown),
            "mail" | "email" => Ok(Self::Mail),
            "calculator" | "calc" => Ok(Self::Calculator),
            _ => Err(format!(
                "unknown media action '{s}' (expected next, prev, play_pause, stop, mute, volume_up, volume_down, select, mail or calculator)"
            )),
        }
    }
}

/// Verified keyboard shortcuts and window-management actions.
///
/// Keyboard shortcuts use `70 <mods> <usage>` (mods: 01=Ctrl, 02=Shift,
/// 04=Alt, 08=Win). "My Computer" uses the consumer code `80 94 01`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    Copy,
    Paste,
    Cut,
    SelectAll,
    New,
    Save,
    Print,
    /// Stored as `70 08 08` (Win+E) in the vendor exe, despite the "Open" label.
    Open,
    Undo,
    CloseWindow,
    ShowDesktop,
    Run,
    Minimize,
    Maximize,
    MyComputer,
}

impl ShortcutAction {
    pub const ALL: [ShortcutAction; 15] = [
        Self::Copy,
        Self::Paste,
        Self::Cut,
        Self::SelectAll,
        Self::New,
        Self::Save,
        Self::Print,
        Self::Undo,
        Self::Open,
        Self::CloseWindow,
        Self::ShowDesktop,
        Self::Run,
        Self::Minimize,
        Self::Maximize,
        Self::MyComputer,
    ];

    pub fn code(self) -> [u8; 3] {
        match self {
            Self::Copy => [0x70, 0x01, 0x06],
            Self::Paste => [0x70, 0x01, 0x19],
            Self::Cut => [0x70, 0x01, 0x1b],
            Self::SelectAll => [0x70, 0x01, 0x04],
            Self::New => [0x70, 0x01, 0x11],
            Self::Save => [0x70, 0x01, 0x16],
            Self::Print => [0x70, 0x01, 0x13],
            Self::Open => [0x70, 0x08, 0x08],
            Self::Undo => [0x70, 0x01, 0x1d],
            Self::CloseWindow => [0x70, 0x04, 0x3d],
            Self::ShowDesktop => [0x70, 0x08, 0x07],
            Self::Run => [0x70, 0x08, 0x15],
            Self::Minimize => [0x70, 0x08, 0x51],
            Self::Maximize => [0x70, 0x08, 0x52],
            Self::MyComputer => [0x80, 0x94, 0x01],
        }
    }

    pub fn canonical(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Paste => "paste",
            Self::Cut => "cut",
            Self::SelectAll => "select_all",
            Self::New => "new",
            Self::Save => "save",
            Self::Print => "print",
            Self::Open => "open",
            Self::Undo => "undo",
            Self::CloseWindow => "close_window",
            Self::ShowDesktop => "show_desktop",
            Self::Run => "run",
            Self::Minimize => "minimize",
            Self::Maximize => "maximize",
            Self::MyComputer => "my_computer",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Copy => "Copy (Ctrl+C)",
            Self::Paste => "Paste (Ctrl+V)",
            Self::Cut => "Cut (Ctrl+X)",
            Self::SelectAll => "Select All (Ctrl+A)",
            Self::New => "New (Ctrl+N)",
            Self::Save => "Save (Ctrl+S)",
            Self::Print => "Print (Ctrl+P)",
            Self::Open => "Open (Win+E)",
            Self::Undo => "Undo (Ctrl+Z)",
            Self::CloseWindow => "Close Window (Alt+F4)",
            Self::ShowDesktop => "Show Desktop (Win+D)",
            Self::Run => "Run (Win+R)",
            Self::Minimize => "Minimize (Win+Down)",
            Self::Maximize => "Maximize (Win+Up)",
            Self::MyComputer => "My Computer",
        }
    }
}

impl fmt::Display for ShortcutAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.canonical())
    }
}

impl FromStr for ShortcutAction {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let norm: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .map(|c| match c {
                ' ' | '-' => '_',
                other => other,
            })
            .collect();
        match norm.as_str() {
            "copy" | "ctrl+c" | "ctrl_c" => Ok(Self::Copy),
            "paste" | "ctrl+v" | "ctrl_v" => Ok(Self::Paste),
            "cut" | "ctrl+x" | "ctrl_x" => Ok(Self::Cut),
            "select_all" | "ctrl+a" | "ctrl_a" | "selectall" => Ok(Self::SelectAll),
            "new" | "ctrl+n" | "ctrl_n" => Ok(Self::New),
            "save" | "ctrl+s" | "ctrl_s" => Ok(Self::Save),
            "print" | "ctrl+p" | "ctrl_p" => Ok(Self::Print),
            "open" | "win+e" | "win_e" => Ok(Self::Open),
            "undo" | "ctrl+z" | "ctrl_z" => Ok(Self::Undo),
            "close_window" | "close" | "alt+f4" | "alt_f4" => Ok(Self::CloseWindow),
            "show_desktop" | "desktop" | "win+d" | "win_d" => Ok(Self::ShowDesktop),
            "run" | "win+r" | "win_r" => Ok(Self::Run),
            "minimize" | "win+down" | "win_down" => Ok(Self::Minimize),
            "maximize" | "win+up" | "win_up" => Ok(Self::Maximize),
            "my_computer" | "mycomputer" | "computer" => Ok(Self::MyComputer),
            _ => Err(format!(
                "unknown shortcut '{s}' (expected copy, paste, cut, select_all, new, save, print, open, undo, close_window, show_desktop, run, minimize, maximize or my_computer)"
            )),
        }
    }
}

/// A button action binding, encoded as a 3-byte action code.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub enum ButtonAction {
    LeftClick,
    RightClick,
    MiddleClick,
    Backward,
    Forward,
    DpiLoop,
    DpiPlus,
    DpiMinus,
    /// DPI Lock: 200..=1200 in 100-DPI steps (`50 <dpi/100 - 1> 00`).
    DpiLock(u16),
    /// Three Click / Triple Click preset: `30 32 03` (50 ms x 3).
    ThreeClick,
    /// Fire Key: `30 <interval 5..=255> <count 0..=255>`.
    FireKey { interval: u8, count: u8 },
    /// Switch Effect: `60 04 00` (bytes verified; exact firmware semantics unverified).
    SwitchEffect,
    Media(MediaAction),
    Shortcut(ShortcutAction),
    Disable,
}

impl ButtonAction {
    /// The verified 3-byte action code sent as packet bytes 8..=10.
    pub fn action_code(self) -> Result<[u8; 3], String> {
        match self {
            Self::LeftClick => Ok([0x10, 0x01, 0x00]),
            Self::RightClick => Ok([0x10, 0x02, 0x00]),
            Self::MiddleClick => Ok([0x10, 0x04, 0x00]),
            Self::Backward => Ok([0x10, 0x08, 0x00]),
            Self::Forward => Ok([0x10, 0x10, 0x00]),
            Self::DpiLoop => Ok([0x40, 0x01, 0x00]),
            Self::DpiPlus => Ok([0x40, 0x02, 0x00]),
            Self::DpiMinus => Ok([0x40, 0x03, 0x00]),
            Self::DpiLock(dpi) => {
                if !(200..=1200).contains(&dpi) || dpi % 100 != 0 {
                    return Err(format!(
                        "DPI Lock value {dpi} is invalid (expected 200..=1200 in steps of 100)"
                    ));
                }
                Ok([0x50, (dpi / 100 - 1) as u8, 0x00])
            }
            Self::ThreeClick => Ok([0x30, 0x32, 0x03]),
            Self::FireKey { interval, count } => {
                if interval < 5 {
                    return Err(format!(
                        "Fire Key interval {interval} ms is invalid (expected 5..=255)"
                    ));
                }
                Ok([0x30, interval, count])
            }
            Self::SwitchEffect => Ok([0x60, 0x04, 0x00]),
            Self::Media(m) => Ok(m.code()),
            Self::Shortcut(s) => Ok(s.code()),
            Self::Disable => Ok([0x00, 0x00, 0x00]),
        }
    }

    /// Reverse of [`Self::action_code`] for verified codes.
    pub fn from_code(code: [u8; 3]) -> Result<Self, String> {
        let [b0, b1, b2] = code;
        match b0 {
            0x00 if b1 == 0 && b2 == 0 => Ok(Self::Disable),
            0x10 if b2 == 0 => match b1 {
                0x01 => Ok(Self::LeftClick),
                0x02 => Ok(Self::RightClick),
                0x04 => Ok(Self::MiddleClick),
                0x08 => Ok(Self::Backward),
                0x10 => Ok(Self::Forward),
                _ => Err(format!("unknown mouse button mask 0x{b1:02x}")),
            },
            0x30 => {
                if b1 == 0x32 && b2 == 0x03 {
                    Ok(Self::ThreeClick)
                } else if b1 >= 5 {
                    Ok(Self::FireKey {
                        interval: b1,
                        count: b2,
                    })
                } else {
                    Err(format!("invalid fire-key interval {b1}"))
                }
            }
            0x40 if b2 == 0 => match b1 {
                0x01 => Ok(Self::DpiLoop),
                0x02 => Ok(Self::DpiPlus),
                0x03 => Ok(Self::DpiMinus),
                _ => Err(format!("unknown DPI action subtype 0x{b1:02x}")),
            },
            0x50 if b2 == 0 && (1..=11).contains(&b1) => {
                Ok(Self::DpiLock((u16::from(b1) + 1) * 100))
            }
            0x60 if b1 == 0x04 && b2 == 0x00 => Ok(Self::SwitchEffect),
            0x70 => {
                for s in ShortcutAction::ALL {
                    if s.code() == code {
                        return Ok(Self::Shortcut(s));
                    }
                }
                Err(format!(
                    "unverified keyboard shortcut code {b0:02x} {b1:02x} {b2:02x}"
                ))
            }
            0x80 => {
                for m in MediaAction::ALL {
                    if m.code() == code {
                        return Ok(Self::Media(m));
                    }
                }
                if code == ShortcutAction::MyComputer.code() {
                    return Ok(Self::Shortcut(ShortcutAction::MyComputer));
                }
                Err(format!(
                    "unknown consumer usage 0x{:02x}{:02x}",
                    b2, b1
                ))
            }
            _ => Err(format!(
                "unverified or unknown action code {b0:02x} {b1:02x} {b2:02x}"
            )),
        }
    }

    /// Canonical TOML / CLI representation.
    pub fn canonical(self) -> String {
        match self {
            Self::LeftClick => "left_click".into(),
            Self::RightClick => "right_click".into(),
            Self::MiddleClick => "middle_click".into(),
            Self::Backward => "backward".into(),
            Self::Forward => "forward".into(),
            Self::DpiLoop => "dpi_loop".into(),
            Self::DpiPlus => "dpi+".into(),
            Self::DpiMinus => "dpi-".into(),
            Self::DpiLock(dpi) => format!("dpi_lock:{dpi}"),
            Self::ThreeClick => "three_click".into(),
            Self::FireKey { interval, count } => format!("fire_key:{interval}:{count}"),
            Self::SwitchEffect => "switch_effect".into(),
            Self::Media(m) => format!("media:{m}"),
            Self::Shortcut(s) => format!("shortcut:{s}"),
            Self::Disable => "disable".into(),
        }
    }
}

impl fmt::Display for ButtonAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical())
    }
}

impl FromStr for ButtonAction {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let raw = s.trim().to_ascii_lowercase();
        let norm = raw.replace(' ', "_");
        let (head, rest) = match norm.split_once(':') {
            Some((h, r)) => (h, Some(r)),
            None => (norm.as_str(), None),
        };
        let no_extra = |action: ButtonAction| -> Result<ButtonAction, String> {
            if rest.is_some() {
                Err(format!("action '{s}' does not take arguments"))
            } else {
                Ok(action)
            }
        };
        match head {
            "left_click" | "leftclick" | "left" | "lmb" => no_extra(Self::LeftClick),
            "right_click" | "rightclick" | "right" | "rmb" => no_extra(Self::RightClick),
            "middle_click" | "middleclick" | "middle" | "mmb" | "wheel" => {
                no_extra(Self::MiddleClick)
            }
            "backward" | "back" | "mouse4" | "mouse_4" => no_extra(Self::Backward),
            "forward" | "fwd" | "mouse5" | "mouse_5" => no_extra(Self::Forward),
            "dpi_loop" | "dpiloop" | "loop" => no_extra(Self::DpiLoop),
            "dpi+" | "dpiplus" | "dpi_plus" | "dpi_up" => no_extra(Self::DpiPlus),
            "dpi-" | "dpiminus" | "dpi_minus" | "dpi_down" => no_extra(Self::DpiMinus),
            "dpi_lock" | "dpilock" => {
                let arg = rest.ok_or_else(|| {
                    "dpi_lock needs a DPI value: dpilock:<200..1200> (step 100)".to_string()
                })?;
                let dpi: u16 = arg
                    .parse()
                    .map_err(|_| format!("invalid DPI Lock value '{arg}' (expected 200..=1200)"))?;
                let action = Self::DpiLock(dpi);
                action.action_code()?;
                Ok(action)
            }
            "three_click" | "threeclick" | "triple_click" | "tripleclick" => {
                no_extra(Self::ThreeClick)
            }
            "fire_key" | "firekey" | "fire" => {
                let arg = rest.ok_or_else(|| {
                    "fire_key needs interval and count: firekey:<5..255>:<0..255>".to_string()
                })?;
                let (iv, cnt) = arg.split_once(':').ok_or_else(|| {
                    "fire_key needs interval and count: firekey:<5..255>:<0..255>".to_string()
                })?;
                let interval: u8 = iv.parse().map_err(|_| {
                    format!("invalid Fire Key interval '{iv}' (expected 5..=255 ms)")
                })?;
                let count: u8 = cnt.parse().map_err(|_| {
                    format!("invalid Fire Key loop count '{cnt}' (expected 0..=255)")
                })?;
                let action = Self::FireKey { interval, count };
                action.action_code()?;
                Ok(action)
            }
            "switch_effect" | "switcheffect" => no_extra(Self::SwitchEffect),
            "media" => {
                let arg = rest.ok_or_else(|| {
                    "media needs an action: media:next|prev|play_pause|stop|mute|volume_up|volume_down|select|mail|calculator".to_string()
                })?;
                Ok(Self::Media(arg.parse()?))
            }
            "shortcut" | "office" | "window" => {
                let arg = rest.ok_or_else(|| {
                    "shortcut needs a name: shortcut:copy|paste|cut|select_all|new|save|print|open|undo|close_window|show_desktop|run|minimize|maximize|my_computer".to_string()
                })?;
                let arg = match (head, arg) {
                    ("window", "close") => "close_window",
                    ("window", "desktop") => "show_desktop",
                    _ => arg,
                };
                Ok(Self::Shortcut(arg.parse()?))
            }
            "disable" | "none" | "off" => no_extra(Self::Disable),
            _ => Err(format!(
                "unknown button action '{s}' (examples: left_click, right_click, dpi_loop, dpi+, dpi-, dpilock:800, threeclick, firekey:50:3, media:play_pause, shortcut:copy, disable)"
            )),
        }
    }
}

impl From<ButtonAction> for String {
    fn from(a: ButtonAction) -> Self {
        a.canonical()
    }
}

impl TryFrom<String> for ButtonAction {
    type Error = String;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

// ---------------------------------------------------------------------------
// Full configuration -> ordered packet list
// ---------------------------------------------------------------------------

/// Builds every packet needed to apply `cfg`, consuming one sequence byte per
/// packet. Order: DPI stages, DPI colors, polling, lighting, LOD, debounce,
/// power-down, motion wake-up, then button bindings for wire IDs 0..=5.
pub fn build_config_packets(
    cfg: &Config,
    seq: &mut Seq,
    sensor: SensorKind,
) -> Result<Vec<[u8; PACKET_LEN]>, String> {
    let mut packets = Vec::with_capacity(14);
    packets.push(build_dpi_packet(
        seq.next(),
        &cfg.dpi_stages,
        &cfg.dpi_enabled,
        cfg.active_dpi_stage,
        sensor,
    )?);
    packets.push(build_dpi_colors_packet(seq.next(), &cfg.dpi_colors));
    packets.push(build_polling_packet(seq.next(), cfg.polling_rate));
    let light_colors = cfg.lighting.colors_for_mode();
    packets.push(build_lighting_packet(
        seq.next(),
        cfg.lighting.mode,
        cfg.lighting.brightness,
        cfg.lighting.speed,
        cfg.lighting.direction,
        &light_colors,
    )?);
    packets.push(build_lod_packet(seq.next(), cfg.lod_mm)?);
    packets.push(build_debounce_packet(seq.next(), cfg.debounce_ms)?);
    packets.push(build_powerdown_packet(
        seq.next(),
        cfg.powerdown_min,
        cfg.lights_off_on_move,
    )?);
    packets.push(build_motion_wakeup_packet(seq.next(), cfg.motion_wakeup));
    for (wire_id, action) in cfg.buttons.as_wire().into_iter().enumerate() {
        packets.push(build_button_packet(seq.next(), wire_id as u8, action)?);
    }
    Ok(packets)
}

/// Convenience helper: all packets for `cfg` with a fresh sequence starting at 1.
pub fn preview_config_packets(
    cfg: &Config,
    sensor: SensorKind,
) -> Result<Vec<[u8; PACKET_LEN]>, String> {
    let mut seq = Seq::default();
    build_config_packets(cfg, &mut seq, sensor)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(pkt: &[u8; PACKET_LEN]) -> String {
        format_hex(pkt)
    }

    fn zero_padded(prefix: &[u8]) -> [u8; PACKET_LEN] {
        let mut p = [0u8; PACKET_LEN];
        p[..prefix.len()].copy_from_slice(prefix);
        p
    }

    #[test]
    fn handshake_packet_exact() {
        let p = build_handshake(1);
        assert_eq!(
            hex(&p),
            "0c010f00010101ff00000000000000000000000000000000000000000000000000"
        );
        assert_eq!(p, zero_padded(&[0x0c, 0x01, 0x0f, 0x00, 0x01, 0x01, 0x01, 0xff]));
        assert_eq!(p.len(), 33);
        // Sequence byte is honoured.
        assert_eq!(build_handshake(0x2a)[4], 0x2a);
    }

    #[test]
    fn battery_query_packet_exact() {
        let p = build_battery_query(7);
        assert_eq!(
            p,
            zero_padded(&[0x0c, 0x01, 0x20, 0x00, 0x07, 0x00, 0x00])
        );
        assert_eq!(p[5], 0x00);
        assert_eq!(p[6], 0x00);
    }

    #[test]
    fn seq_cycles_one_to_255() {
        let mut seq = Seq::default();
        let first: Vec<u8> = (0..260).map(|_| seq.next()).collect();
        assert_eq!(first[0], 1);
        assert_eq!(first[1], 2);
        assert_eq!(first[254], 255);
        assert_eq!(first[255], 1); // wraps 255 -> 1, never emits 0
        assert_eq!(first[256], 2);
        assert_eq!(first[259], 5);
        assert!(first.iter().all(|b| *b != 0));
    }

    #[test]
    fn battery_reply_parser_normal() {
        let mut r = [0u8; PACKET_LEN];
        r[0] = 0x0c;
        r[2] = 0x20;
        r[3] = 0x00;
        r[15] = 0x95;
        r[18] = 82;
        r[19] = 0;
        let info = parse_battery_reply(&r).unwrap();
        assert_eq!(info.sensor_id, 0x95);
        assert_eq!(info.sensor_name(), "PAW3395");
        assert_eq!(info.battery_pct, 82);
        assert_eq!(info.charging, ChargingState::Normal);
        assert!(!info.m909_flag);
    }

    #[test]
    fn battery_reply_parser_charging_and_complete() {
        let mut r = [0u8; PACKET_LEN];
        r[2] = 0x20;
        r[15] = 0x25;
        r[18] = 41;
        r[19] = 1;
        let info = parse_battery_reply(&r).unwrap();
        assert_eq!(info.sensor_name(), "PAW3325");
        assert_eq!(info.battery_pct, 41);
        assert_eq!(info.charging, ChargingState::Charging);
        assert!(info.charging.is_charging());

        // State 2 = charging complete -> forces 100 %.
        r[18] = 73;
        r[19] = 2;
        let info = parse_battery_reply(&r).unwrap();
        assert_eq!(info.battery_pct, 100);
        assert_eq!(info.charging, ChargingState::Complete);
        assert_eq!(info.charging.label(), "Charged");
    }

    #[test]
    fn battery_reply_parser_m909_and_clamp() {
        let mut r = [0u8; PACKET_LEN];
        r[2] = 0x20;
        r[8..12].copy_from_slice(b"M909");
        r[15] = 0x27;
        r[18] = 150; // > 100 is clamped to 0 by the vendor parser
        r[19] = 0;
        r[21] = 0;
        let info = parse_battery_reply(&r).unwrap();
        assert_eq!(info.battery_pct, 0);
        assert_eq!(info.sensor_name(), "PAW3327");
        assert!(!info.m909_flag, "M909 without reply[21] != 0 is not flagged");

        r[18] = 55;
        r[21] = 1;
        let info = parse_battery_reply(&r).unwrap();
        assert!(info.m909_flag);
        assert_eq!(info.battery_pct, 55);

        r[8..12].copy_from_slice(b"XXXX");
        let info = parse_battery_reply(&r).unwrap();
        assert!(!info.m909_flag);
    }

    #[test]
    fn battery_reply_parser_rejects_wrong_command() {
        let mut r = [0u8; PACKET_LEN];
        r[2] = 0x21;
        assert!(parse_battery_reply(&r).is_err());
        r[2] = 0x20;
        r[3] = 0x01;
        assert!(parse_battery_reply(&r).is_err());
    }

    #[test]
    fn sensor_names_cover_exe_table() {
        assert_eq!(sensor_name(0x04), "PAW3104");
        assert_eq!(sensor_name(0x25), "PAW3325");
        assert_eq!(sensor_name(0x27), "PAW3327");
        assert_eq!(sensor_name(0x70), "PAW3370");
        assert_eq!(sensor_name(0x95), "PAW3395");
        assert_eq!(sensor_name(0x99), "PAW3399");
        assert_eq!(sensor_name(0xab), "Unknown");
        assert_eq!(sensor_label(0x95), "PAW3395 (0x95)");
        assert_eq!(sensor_label(0x25), "PAW3325 (0x25)");
    }

    #[test]
    fn sensor_kind_ids_and_parsing() {
        assert_eq!(SensorKind::default(), SensorKind::Paw3325);
        assert_eq!(SensorKind::from_id(0x25), SensorKind::Paw3325);
        assert_eq!(SensorKind::from_id(0x95), SensorKind::Paw3395);
        assert_eq!(SensorKind::from_id(0x27), SensorKind::Other(0x27));
        assert_eq!(SensorKind::Paw3325.id(), 0x25);
        assert_eq!(SensorKind::Paw3395.id(), 0x95);
        assert_eq!(SensorKind::Other(0x27).id(), 0x27);
        assert_eq!(SensorKind::Paw3325.label(), "PAW3325 (0x25)");
        assert_eq!(SensorKind::Paw3395.label(), "PAW3395 (0x95)");
        assert_eq!(SensorKind::Other(0x27).name(), "PAW3327");
        assert_eq!(SensorKind::Other(0x27).label(), "PAW3327 (0x27)");
        assert_eq!("0x25".parse::<SensorKind>().unwrap(), SensorKind::Paw3325);
        assert_eq!("paw3395".parse::<SensorKind>().unwrap(), SensorKind::Paw3395);
        assert!("paw3311".parse::<SensorKind>().is_err());
        assert_eq!(SensorKind::Paw3325.to_string(), "paw3325");
        assert_eq!(SensorKind::Paw3395.to_string(), "paw3395");
    }

    #[test]
    fn polling_rate_codes() {
        assert_eq!(PollingRate::Hz125.wire_code(), 0x08);
        assert_eq!(PollingRate::Hz250.wire_code(), 0x04);
        assert_eq!(PollingRate::Hz500.wire_code(), 0x02);
        assert_eq!(PollingRate::Hz1000.wire_code(), 0x01);
        for r in PollingRate::ALL {
            assert_eq!(PollingRate::from_wire_code(r.wire_code()), Some(r));
            assert_eq!(PollingRate::from_hz(r.hz()), Some(r));
        }
        assert_eq!("1000".parse::<PollingRate>().unwrap(), PollingRate::Hz1000);
        assert_eq!("250 Hz".parse::<PollingRate>().unwrap(), PollingRate::Hz250);
        assert!("333".parse::<PollingRate>().is_err());
    }

    #[test]
    fn polling_packets_exact() {
        assert_eq!(
            build_polling_packet(1, PollingRate::Hz500),
            zero_padded(&[0x0c, 0x01, 0x07, 0x00, 0x01, 0x01, 0x01, 0x02])
        );
        assert_eq!(build_polling_packet(2, PollingRate::Hz125)[7], 0x08);
        assert_eq!(build_polling_packet(3, PollingRate::Hz250)[7], 0x04);
        assert_eq!(build_polling_packet(4, PollingRate::Hz1000)[7], 0x01);
    }

    #[test]
    fn paw3325_table_matches_exe() {
        assert_eq!(PAW3325_DPI_TABLE.len(), 59);
        // Indices 0..=48: (idx + 2) * 100 -> 200..=5000 in 100-DPI steps.
        for idx in 0..=48usize {
            assert_eq!(PAW3325_DPI_TABLE[idx], ((idx + 2) * 100) as u16);
        }
        assert_eq!(
            &PAW3325_DPI_TABLE[49..],
            &[5500, 6000, 6400, 7000, 7500, 8000, 8500, 9000, 9500, 10000]
        );
        // default0.psf XYSetting indices [08, 0E, 16, 1E, 30, 32, 32, 32]
        // map to wire codes idx+1 [09, 0F, 17, 1F, 31, 33, 33, 33].
        let indices = [0x08usize, 0x0e, 0x16, 0x1e, 0x30, 0x32, 0x32, 0x32];
        let codes: Vec<u16> = indices.iter().map(|&i| (i + 1) as u16).collect();
        assert_eq!(codes, [0x09, 0x0f, 0x17, 0x1f, 0x31, 0x33, 0x33, 0x33]);
        let dpis: Vec<u16> = indices.iter().map(|&i| PAW3325_DPI_TABLE[i]).collect();
        assert_eq!(dpis, [1000, 1600, 2400, 3200, 5000, 6000, 6000, 6000]);
    }

    #[test]
    fn dpi_formula_round_trips_paw3325() {
        let sensor = SensorKind::Paw3325;
        assert_eq!(sensor.min_dpi(), 200);
        assert_eq!(sensor.max_dpi(), 10_000);
        assert_eq!(sensor.valid_dpi_steps(), PAW3325_DPI_TABLE.to_vec());
        assert_eq!(sensor.dpi_to_wire_code(200).unwrap(), 1);
        assert_eq!(sensor.dpi_to_wire_code(1000).unwrap(), 9);
        assert_eq!(sensor.dpi_to_wire_code(5000).unwrap(), 49);
        assert_eq!(sensor.dpi_to_wire_code(5500).unwrap(), 50);
        assert_eq!(sensor.dpi_to_wire_code(6000).unwrap(), 51);
        assert_eq!(sensor.dpi_to_wire_code(10_000).unwrap(), 59);
        assert_eq!(sensor.encode_dpi(2400).unwrap(), 0x17);
        assert_eq!(sensor.decode_dpi(0x1f), Some(3200));
        assert_eq!(sensor.wire_code_to_dpi(1), Some(200));
        assert_eq!(sensor.wire_code_to_dpi(59), Some(10_000));
        assert_eq!(sensor.wire_code_to_dpi(0), None);
        assert_eq!(sensor.wire_code_to_dpi(60), None);
        for (idx, dpi) in PAW3325_DPI_TABLE.iter().enumerate() {
            let code = sensor.dpi_to_wire_code(*dpi).unwrap();
            assert_eq!(code, (idx + 1) as u16);
            assert_eq!(sensor.wire_code_to_dpi(code), Some(*dpi));
        }
        for bad in [0u16, 50, 100, 150, 250, 1050, 5100, 5300, 6500, 10_100, 26_000] {
            assert!(sensor.dpi_to_wire_code(bad).is_err(), "{bad} should be invalid");
        }
    }

    #[test]
    fn dpi_formula_round_trips_paw3395() {
        let sensor = SensorKind::Paw3395;
        assert_eq!(sensor.min_dpi(), 50);
        assert_eq!(sensor.max_dpi(), 26_000);
        assert_eq!(sensor.valid_dpi_steps().len(), 520);
        assert_eq!(sensor.dpi_to_wire_code(50).unwrap(), 0);
        assert_eq!(sensor.dpi_to_wire_code(500).unwrap(), 9);
        assert_eq!(sensor.dpi_to_wire_code(26_000).unwrap(), 519);
        assert_eq!(sensor.encode_dpi(1600).unwrap(), 31);
        assert_eq!(sensor.decode_dpi(0x17), Some(1200));
        assert_eq!(sensor.wire_code_to_dpi(0), Some(50));
        assert_eq!(sensor.wire_code_to_dpi(519), Some(26_000));
        assert_eq!(sensor.wire_code_to_dpi(520), None);
        for dpi in (50..=26_000u16).step_by(50) {
            let code = sensor.dpi_to_wire_code(dpi).unwrap();
            assert_eq!(sensor.wire_code_to_dpi(code), Some(dpi));
        }
        for bad in [0u16, 49, 75, 26_050] {
            assert!(sensor.dpi_to_wire_code(bad).is_err());
        }
    }

    #[test]
    fn dpi_snapping_both_sensors() {
        let p32 = SensorKind::Paw3325;
        assert_eq!(p32.snap_dpi(0), 200);
        assert_eq!(p32.snap_dpi(240), 200);
        assert_eq!(p32.snap_dpi(260), 300);
        assert_eq!(p32.snap_dpi(1000), 1000);
        assert_eq!(p32.snap_dpi(5100), 5000);
        assert_eq!(p32.snap_dpi(5300), 5500);
        assert_eq!(p32.snap_dpi(9999), 10_000);
        assert_eq!(p32.snap_dpi(20_000), 10_000);
        let p39 = SensorKind::Paw3395;
        assert_eq!(p39.snap_dpi(0), 50);
        assert_eq!(p39.snap_dpi(74), 50);
        assert_eq!(p39.snap_dpi(75), 100);
        assert_eq!(p39.snap_dpi(1599), 1600);
        assert_eq!(p39.snap_dpi(30_000), 26_000);
    }

    #[test]
    fn other_sensor_falls_back_to_paw3325() {
        let other = SensorKind::from_id(0x27);
        assert_eq!(other, SensorKind::Other(0x27));
        assert!(other.uses_paw3325_table());
        assert_eq!(other.min_dpi(), 200);
        assert_eq!(other.max_dpi(), 10_000);
        assert_eq!(other.dpi_to_wire_code(6000).unwrap(), 51);
        assert_eq!(other.wire_code_to_dpi(9), Some(1000));
        assert!(other.dpi_to_wire_code(1050).is_err());
    }

    #[test]
    fn default_dpi_packet_exact_paw3325() {
        let cfg = Config::default();
        let mut seq = Seq::default();
        let p = build_dpi_packet(
            seq.next(),
            &cfg.dpi_stages,
            &cfg.dpi_enabled,
            cfg.active_dpi_stage,
            SensorKind::Paw3325,
        )
        .unwrap();
        assert_eq!(
            hex(&p),
            "0c010500010112363f09000f0017001f0031003300330033000000000000000000"
        );
        // Header + 18-byte payload at bytes 7..=24, remainder zero.
        assert_eq!(p[6], 0x12);
        assert_eq!(p[7], 0x36); // active stage 2 -> (2+1)<<4 | popcount(0x3f)=6
        assert_eq!(p[8], 0x3f);
        assert_eq!(&p[9..25], &[
            0x09, 0x00, 0x0f, 0x00, 0x17, 0x00, 0x1f, 0x00, 0x31, 0x00, 0x33, 0x00,
            0x33, 0x00, 0x33, 0x00,
        ]);
        assert_eq!(&p[25..], &[0u8; 8]);
    }

    #[test]
    fn default_dpi_packet_exact_paw3395() {
        let cfg = Config::default();
        let mut seq = Seq::default();
        let p = build_dpi_packet(
            seq.next(),
            &cfg.dpi_stages,
            &cfg.dpi_enabled,
            cfg.active_dpi_stage,
            SensorKind::Paw3395,
        )
        .unwrap();
        assert_eq!(
            hex(&p),
            "0c010500010112363f13001f002f003f0063007700770077000000000000000000"
        );
        for (i, dpi) in cfg.dpi_stages.iter().enumerate() {
            let code = u16::from_le_bytes([p[9 + i * 2], p[10 + i * 2]]);
            assert_eq!(code, *dpi / 50 - 1);
            assert_eq!(SensorKind::Paw3395.wire_code_to_dpi(code), Some(*dpi));
        }
    }

    #[test]
    fn dpi_packet_layout_and_round_trip_both_sensors() {
        // PAW3395: full 50..26000 range, including codes > 255.
        let stages39 = [50u16, 400, 800, 1600, 3200, 6400, 12_800, 26_000];
        let enabled = [true, true, true, true, true, true, true, true];
        let p = build_dpi_packet(9, &stages39, &enabled, 7, SensorKind::Paw3395).unwrap();
        assert_eq!(p[0..7], [0x0c, 0x01, 0x05, 0x00, 0x09, 0x01, 0x12]);
        assert_eq!(p[7], 0x88); // (7+1)<<4 | 8
        assert_eq!(p[8], 0xff);
        for (i, dpi) in stages39.iter().enumerate() {
            let code = u16::from_le_bytes([p[9 + i * 2], p[10 + i * 2]]);
            assert_eq!(code, *dpi / 50 - 1);
            assert_eq!(SensorKind::Paw3395.wire_code_to_dpi(code), Some(*dpi));
        }
        assert_eq!(&p[25..], &[0u8; 8]);
        let p = build_dpi_packet(1, &[26_000; 8], &[false; 8], 0, SensorKind::Paw3395).unwrap();
        assert_eq!(p[7], 0x10);
        assert_eq!(p[8], 0x00);
        assert_eq!(&p[9..11], &[0x07, 0x02]);
        assert_eq!(&p[23..25], &[0x07, 0x02]);

        // PAW3325: discrete 59-entry table, wire code = index + 1.
        let stages32 = [200u16, 1000, 1600, 2400, 5000, 6000, 8000, 10_000];
        let p = build_dpi_packet(5, &stages32, &enabled, 2, SensorKind::Paw3325).unwrap();
        assert_eq!(p[7], 0x38); // active+1=3, popcount=8
        assert_eq!(p[8], 0xff);
        for (i, dpi) in stages32.iter().enumerate() {
            let code = u16::from_le_bytes([p[9 + i * 2], p[10 + i * 2]]);
            let idx = PAW3325_DPI_TABLE.iter().position(|v| v == dpi).unwrap();
            assert_eq!(code, (idx + 1) as u16);
            assert_eq!(SensorKind::Paw3325.wire_code_to_dpi(code), Some(*dpi));
        }
        assert_eq!(&p[25..], &[0u8; 8]);
    }

    #[test]
    fn dpi_packet_popcount_and_active_nibble() {
        let stages = [1000; 8];
        // Only stages 0 and 2 enabled -> mask 0x05, popcount 2.
        let enabled = [true, false, true, false, false, false, false, false];
        for sensor in [SensorKind::Paw3325, SensorKind::Paw3395] {
            let p = build_dpi_packet(1, &stages, &enabled, 2, sensor).unwrap();
            assert_eq!(p[7], 0x32);
            assert_eq!(p[8], 0x05);
            // Active stage out of range.
            assert!(build_dpi_packet(1, &stages, &enabled, 8, sensor).is_err());
        }
        // Invalid stage DPI is rejected per sensor.
        let bad = [1000, 1000, 1000, 1000, 1000, 1000, 1000, 1050];
        assert!(build_dpi_packet(1, &bad, &enabled, 0, SensorKind::Paw3325).is_err());
        assert!(build_dpi_packet(1, &bad, &enabled, 0, SensorKind::Paw3395).is_ok());
        let bad39 = [1000, 1000, 1000, 1000, 1000, 1000, 1000, 1001];
        assert!(build_dpi_packet(1, &bad39, &enabled, 0, SensorKind::Paw3395).is_err());
        assert!(build_dpi_packet(1, &bad39, &enabled, 0, SensorKind::Paw3325).is_err());
    }

    #[test]
    fn dpi_colors_packet_exact() {
        let colors = [
            Rgb::new(0xff, 0x00, 0x00),
            Rgb::new(0x00, 0xff, 0x00),
            Rgb::new(0x00, 0x00, 0xff),
            Rgb::new(0x00, 0xff, 0xff),
            Rgb::new(0xff, 0xff, 0x00),
            Rgb::new(0xff, 0x00, 0xff),
            Rgb::new(0xff, 0xff, 0xff),
            Rgb::new(0xff, 0xff, 0xff),
        ];
        let p = build_dpi_colors_packet(1, &colors);
        assert_eq!(
            hex(&p),
            "0c010600010118ff000000ff000000ff00ffffffff00ff00ffffffffffffff0000"
        );
        assert_eq!(p[6], 0x18);
        assert_eq!(&p[31..], &[0u8; 2]);
    }

    #[test]
    fn rgb_parse_and_format() {
        assert_eq!("#FF0000".parse::<Rgb>().unwrap(), Rgb::new(255, 0, 0));
        assert_eq!("00ff00".parse::<Rgb>().unwrap(), Rgb::new(0, 255, 0));
        assert_eq!("#0f0".parse::<Rgb>().unwrap(), Rgb::new(0, 255, 0));
        assert_eq!(Rgb::new(0x3b, 0x82, 0xf6).to_hex(), "#3B82F6");
        assert!("12345".parse::<Rgb>().is_err());
        assert!("gggggg".parse::<Rgb>().is_err());
    }

    #[test]
    fn default_lighting_packet_exact() {
        let cfg = Config::default();
        let colors = cfg.lighting.colors_for_mode();
        let p = build_lighting_packet(1, cfg.lighting.mode, 1, 1, 0, &colors).unwrap();
        assert_eq!(
            hex(&p),
            "0c0108000101030122000000000000000000000000000000000000000000000000"
        );
        // 25-byte L block at bytes 6..=30; bytes 31..32 zero.
        assert_eq!(&p[6..10], &[0x03, 0x01, 0x22, 0x00]);
        assert_eq!(&p[31..33], &[0, 0]);
    }

    #[test]
    fn lighting_l2_nibbles_are_brightness_high_speed_low() {
        // brightness=0, speed=0 -> 0x11
        let p = build_lighting_packet(1, LightingMode::Wave, 0, 0, 0, &[]).unwrap();
        assert_eq!(p[8], 0x11);
        // brightness=2, speed=0 -> 0x31
        let p = build_lighting_packet(1, LightingMode::Wave, 2, 0, 0, &[]).unwrap();
        assert_eq!(p[8], 0x31);
        // brightness=0, speed=3 -> 0x14
        let p = build_lighting_packet(1, LightingMode::Wave, 0, 3, 0, &[]).unwrap();
        assert_eq!(p[8], 0x14);
        // brightness=3, speed=2 -> 0x43
        let p = build_lighting_packet(1, LightingMode::Wave, 3, 2, 0, &[]).unwrap();
        assert_eq!(p[8], 0x43);
        assert_eq!(p[7], 9); // Wave = mode 9
        assert_eq!(p[6], 2); // L[0] = 2
        // Out-of-range params rejected.
        assert!(build_lighting_packet(1, LightingMode::Off, 4, 0, 0, &[]).is_err());
        assert!(build_lighting_packet(1, LightingMode::Off, 0, 4, 0, &[]).is_err());
        assert!(build_lighting_packet(1, LightingMode::Off, 0, 0, 2, &[]).is_err());
    }

    #[test]
    fn lighting_all_ten_modes_layouts() {
        let a = Rgb::new(0x11, 0x22, 0x33);
        let b = Rgb::new(0x44, 0x55, 0x66);
        let seven = [
            Rgb::new(1, 2, 3),
            Rgb::new(4, 5, 6),
            Rgb::new(7, 8, 9),
            Rgb::new(10, 11, 12),
            Rgb::new(13, 14, 15),
            Rgb::new(16, 17, 18),
            Rgb::new(19, 20, 21),
        ];

        // Mode 0: Off
        let p = build_lighting_packet(1, LightingMode::Off, 0, 0, 0, &[]).unwrap();
        assert_eq!(&p[6..9], &[2, 0, 0x11]);
        assert_eq!(&p[9..], &[0u8; 24]);

        // Mode 1: Colorful Streaming with direction
        let p = build_lighting_packet(1, LightingMode::ColorfulStreaming, 1, 1, 1, &[]).unwrap();
        assert_eq!(&p[6..10], &[3, 1, 0x22, 1]);
        let p = build_lighting_packet(1, LightingMode::ColorfulStreaming, 1, 1, 0, &[]).unwrap();
        assert_eq!(&p[6..10], &[3, 1, 0x22, 0]);

        // Mode 2: Breathing, N colors: L[0] = 3*(N+1), L[3] = N
        for n in 1..=4usize {
            let colors = &seven[..n];
            let p = build_lighting_packet(1, LightingMode::Breathing, 1, 2, 0, colors).unwrap();
            assert_eq!(p[6], (3 * (n + 1)) as u8);
            assert_eq!(p[7], 2);
            assert_eq!(p[8], 0x23);
            assert_eq!(p[9], n as u8);
            for (i, c) in colors.iter().enumerate() {
                assert_eq!(&p[10 + i * 3..13 + i * 3], &[c.r, c.g, c.b]);
            }
            // All bytes after the data are zero.
            let end = 10 + n * 3;
            assert_eq!(&p[end..], &[0u8; 33][..33 - end]);
        }
        // N=7 -> L[0] = 24, total block = 1 + 24 = 25 bytes (fits exactly).
        let p = build_lighting_packet(1, LightingMode::Breathing, 1, 2, 0, &seven).unwrap();
        assert_eq!(p[6], 24);
        assert_eq!(p[9], 7);
        assert_eq!(&p[28..31], &[19, 20, 21]);
        assert_eq!(&p[31..], &[0, 0]);
        assert!(build_lighting_packet(1, LightingMode::Breathing, 1, 1, 0, &[]).is_err());
        assert!(build_lighting_packet(1, LightingMode::Breathing, 1, 1, 0, &[a; 8]).is_err());

        // Mode 3: Steady
        let p = build_lighting_packet(1, LightingMode::Steady, 2, 3, 0, &[a]).unwrap();
        assert_eq!(&p[6..12], &[5, 3, 0x34, 0x11, 0x22, 0x33]);
        assert_eq!(&p[12..], &[0u8; 21]);
        assert!(build_lighting_packet(1, LightingMode::Steady, 0, 0, 0, &[a, b]).is_err());

        // Modes 4, 5, 8, 9: no extra data
        for (mode, code) in [
            (LightingMode::Neon, 4u8),
            (LightingMode::Snake, 5),
            (LightingMode::StarsTwinkle, 8),
            (LightingMode::Wave, 9),
        ] {
            let p = build_lighting_packet(1, mode, 3, 0, 0, &[]).unwrap();
            assert_eq!(&p[6..9], &[2, code, 0x41]);
            assert_eq!(&p[9..], &[0u8; 24]);
        }

        // Mode 6: Colorful Steady, 7 fixed slots
        let p = build_lighting_packet(1, LightingMode::ColorfulSteady, 0, 0, 0, &seven).unwrap();
        assert_eq!(p[6], 23);
        assert_eq!(p[7], 6);
        for (i, c) in seven.iter().enumerate() {
            assert_eq!(&p[9 + i * 3..12 + i * 3], &[c.r, c.g, c.b]);
        }
        assert_eq!(&p[30..], &[0, 0, 0]);
        // Sparse mode 6 keeps fixed slot positions; missing slots stay zero.
        let p = build_lighting_packet(1, LightingMode::ColorfulSteady, 0, 0, 0, &[a]).unwrap();
        assert_eq!(&p[9..12], &[0x11, 0x22, 0x33]);
        assert_eq!(&p[12..30], &[0u8; 18]);

        // Mode 7: Flicker, 2 fixed slots
        let p = build_lighting_packet(1, LightingMode::Flicker, 1, 1, 0, &[a, b]).unwrap();
        assert_eq!(&p[6..15], &[8, 7, 0x22, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66]);
        assert_eq!(&p[15..], &[0u8; 18]);
        assert!(build_lighting_packet(1, LightingMode::Flicker, 1, 1, 0, &[a]).is_err());
    }

    #[test]
    fn lighting_mode_parse_and_labels() {
        assert_eq!("off".parse::<LightingMode>().unwrap(), LightingMode::Off);
        assert_eq!(
            "Colorful Streaming".parse::<LightingMode>().unwrap(),
            LightingMode::ColorfulStreaming
        );
        assert_eq!(
            "colorful-streaming".parse::<LightingMode>().unwrap(),
            LightingMode::ColorfulStreaming
        );
        assert_eq!("stars twinkle".parse::<LightingMode>().unwrap(), LightingMode::StarsTwinkle);
        assert_eq!("Wave".parse::<LightingMode>().unwrap(), LightingMode::Wave);
        assert!("disco".parse::<LightingMode>().is_err());
        for (code, mode) in LightingMode::ALL.iter().enumerate() {
            assert_eq!(mode.code(), code as u8);
            assert_eq!(LightingMode::from_code(code as u8), Some(*mode));
            assert_eq!(mode.canonical().parse::<LightingMode>().unwrap(), *mode);
        }
        assert_eq!(LightingMode::ALL.len(), 10);
        assert!(!LightingMode::Off.uses_colors());
        assert!(LightingMode::Breathing.uses_colors());
        assert!(LightingMode::ColorfulStreaming.supports_direction());
        assert!(!LightingMode::Wave.supports_direction());
    }

    #[test]
    fn lod_packets() {
        assert_eq!(
            build_lod_packet(1, 2).unwrap(),
            zero_padded(&[0x0c, 0x01, 0x09, 0x00, 0x01, 0x01, 0x02, 0x02, 0x00])
        );
        assert_eq!(
            build_lod_packet(3, 1).unwrap(),
            zero_padded(&[0x0c, 0x01, 0x09, 0x00, 0x03, 0x01, 0x02, 0x01, 0x00])
        );
        assert!(build_lod_packet(1, 0).is_err());
        assert!(build_lod_packet(1, 3).is_err());
    }

    #[test]
    fn debounce_packets() {
        assert_eq!(
            build_debounce_packet(1, 12).unwrap(),
            zero_padded(&[0x0c, 0x01, 0x0a, 0x00, 0x01, 0x01, 0x01, 0x0c])
        );
        assert_eq!(build_debounce_packet(1, 0).unwrap()[7], 0);
        assert_eq!(build_debounce_packet(1, 30).unwrap()[7], 30);
        assert!(build_debounce_packet(1, 31).is_err());
    }

    #[test]
    fn powerdown_packets() {
        assert_eq!(
            build_powerdown_packet(1, 6, false).unwrap(),
            zero_padded(&[0x0c, 0x01, 0x0b, 0x00, 0x01, 0x01, 0x02, 0x06, 0x00])
        );
        assert_eq!(
            build_powerdown_packet(2, 10, true).unwrap(),
            zero_padded(&[0x0c, 0x01, 0x0b, 0x00, 0x02, 0x01, 0x02, 0x0a, 0x01])
        );
        assert!(build_powerdown_packet(1, 2, false).is_err());
        assert!(build_powerdown_packet(1, 11, false).is_err());
    }

    #[test]
    fn motion_wakeup_packets() {
        assert_eq!(
            build_motion_wakeup_packet(1, true),
            zero_padded(&[0x0c, 0x01, 0x0c, 0x00, 0x01, 0x01, 0x01, 0x01])
        );
        assert_eq!(
            build_motion_wakeup_packet(1, false),
            zero_padded(&[0x0c, 0x01, 0x0c, 0x00, 0x01, 0x01, 0x01, 0x00])
        );
    }

    #[test]
    fn button_packets_defaults_match_psf() {
        // Wire ID 0 Left, 1 Right, 2 Middle, 3 Backward (= psf Key4), 4 Forward
        // (= psf Key3, swapped by the exe), 5 DPI Loop.
        let cases = [
            (0u8, ButtonAction::LeftClick, [0x10, 0x01, 0x00]),
            (1, ButtonAction::RightClick, [0x10, 0x02, 0x00]),
            (2, ButtonAction::MiddleClick, [0x10, 0x04, 0x00]),
            (3, ButtonAction::Backward, [0x10, 0x08, 0x00]),
            (4, ButtonAction::Forward, [0x10, 0x10, 0x00]),
            (5, ButtonAction::DpiLoop, [0x40, 0x01, 0x00]),
        ];
        for (id, action, code) in cases {
            let p = build_button_packet(1, id, action).unwrap();
            let mut expected = vec![0x0c, 0x01, 0x04, 0x00, 0x01, 0x01, 0x04, id];
            expected.extend_from_slice(&code);
            assert_eq!(p, zero_padded(&expected));
            assert_eq!(ButtonAction::from_code(code).unwrap(), action);
        }
        // e.g. wire ID 3 Backward: 0c01040001010403100800...
        assert_eq!(
            hex(&build_button_packet(1, 3, ButtonAction::Backward).unwrap()),
            "0c0104000101040310080000000000000000000000000000000000000000000000"
        );
    }

    #[test]
    fn button_packet_rejects_bad_id() {
        assert!(build_button_packet(1, 6, ButtonAction::LeftClick).is_err());
        assert!(build_button_packet(1, 255, ButtonAction::Disable).is_err());
    }

    #[test]
    fn all_button_action_codes_and_round_trips() {
        let cases: &[(ButtonAction, [u8; 3])] = &[
            (ButtonAction::LeftClick, [0x10, 0x01, 0x00]),
            (ButtonAction::RightClick, [0x10, 0x02, 0x00]),
            (ButtonAction::MiddleClick, [0x10, 0x04, 0x00]),
            (ButtonAction::Backward, [0x10, 0x08, 0x00]),
            (ButtonAction::Forward, [0x10, 0x10, 0x00]),
            (ButtonAction::DpiLoop, [0x40, 0x01, 0x00]),
            (ButtonAction::DpiPlus, [0x40, 0x02, 0x00]),
            (ButtonAction::DpiMinus, [0x40, 0x03, 0x00]),
            (ButtonAction::DpiLock(200), [0x50, 0x01, 0x00]),
            (ButtonAction::DpiLock(600), [0x50, 0x05, 0x00]),
            (ButtonAction::DpiLock(1200), [0x50, 0x0b, 0x00]),
            (ButtonAction::ThreeClick, [0x30, 0x32, 0x03]),
            (ButtonAction::FireKey { interval: 5, count: 0 }, [0x30, 5, 0]),
            (ButtonAction::FireKey { interval: 255, count: 255 }, [0x30, 0xff, 0xff]),
            (ButtonAction::FireKey { interval: 80, count: 7 }, [0x30, 80, 7]),
            (ButtonAction::SwitchEffect, [0x60, 0x04, 0x00]),
            (ButtonAction::Disable, [0x00, 0x00, 0x00]),
        ];
        for (action, code) in cases {
            assert_eq!(action.action_code().unwrap(), *code, "{action:?}");
            assert_eq!(ButtonAction::from_code(*code).unwrap(), *action, "{code:02x?}");
            let text = action.canonical();
            assert_eq!(text.parse::<ButtonAction>().unwrap(), *action, "{text}");
        }

        // Media table (all ten verified consumer usages).
        let media_codes: &[(MediaAction, [u8; 3])] = &[
            (MediaAction::Select, [0x80, 0x83, 0x01]),
            (MediaAction::Prev, [0x80, 0xb6, 0x00]),
            (MediaAction::Next, [0x80, 0xb5, 0x00]),
            (MediaAction::Stop, [0x80, 0xb7, 0x00]),
            (MediaAction::PlayPause, [0x80, 0xcd, 0x00]),
            (MediaAction::Mute, [0x80, 0xe2, 0x00]),
            (MediaAction::VolumeUp, [0x80, 0xe9, 0x00]),
            (MediaAction::VolumeDown, [0x80, 0xea, 0x00]),
            (MediaAction::Mail, [0x80, 0x8a, 0x01]),
            (MediaAction::Calculator, [0x80, 0x92, 0x01]),
        ];
        for (m, code) in media_codes {
            let action = ButtonAction::Media(*m);
            assert_eq!(action.action_code().unwrap(), *code);
            assert_eq!(ButtonAction::from_code(*code).unwrap(), action);
            let text = action.canonical();
            assert_eq!(text.parse::<ButtonAction>().unwrap(), action, "{text}");
        }

        // Shortcut / window table.
        let shortcut_codes: &[(ShortcutAction, [u8; 3])] = &[
            (ShortcutAction::Copy, [0x70, 0x01, 0x06]),
            (ShortcutAction::Paste, [0x70, 0x01, 0x19]),
            (ShortcutAction::Cut, [0x70, 0x01, 0x1b]),
            (ShortcutAction::SelectAll, [0x70, 0x01, 0x04]),
            (ShortcutAction::New, [0x70, 0x01, 0x11]),
            (ShortcutAction::Save, [0x70, 0x01, 0x16]),
            (ShortcutAction::Print, [0x70, 0x01, 0x13]),
            (ShortcutAction::Open, [0x70, 0x08, 0x08]),
            (ShortcutAction::Undo, [0x70, 0x01, 0x1d]),
            (ShortcutAction::CloseWindow, [0x70, 0x04, 0x3d]),
            (ShortcutAction::ShowDesktop, [0x70, 0x08, 0x07]),
            (ShortcutAction::Run, [0x70, 0x08, 0x15]),
            (ShortcutAction::Minimize, [0x70, 0x08, 0x51]),
            (ShortcutAction::Maximize, [0x70, 0x08, 0x52]),
            (ShortcutAction::MyComputer, [0x80, 0x94, 0x01]),
        ];
        for (s, code) in shortcut_codes {
            let action = ButtonAction::Shortcut(*s);
            assert_eq!(action.action_code().unwrap(), *code);
            assert_eq!(ButtonAction::from_code(*code).unwrap(), action);
            let text = action.canonical();
            assert_eq!(text.parse::<ButtonAction>().unwrap(), action, "{text}");
        }
    }

    #[test]
    fn button_action_validation() {
        assert!(ButtonAction::DpiLock(100).action_code().is_err());
        assert!(ButtonAction::DpiLock(250).action_code().is_err());
        assert!(ButtonAction::DpiLock(1300).action_code().is_err());
        assert!(ButtonAction::FireKey { interval: 4, count: 1 }.action_code().is_err());
        assert!(ButtonAction::FireKey { interval: 0, count: 0 }.action_code().is_err());
        // Unverified / unknown wire codes are never produced.
        assert!(ButtonAction::from_code([0x20, 0x01, 0x00]).is_err());
        assert!(ButtonAction::from_code([0x0f, 0x00, 0x00]).is_err());
        assert!(ButtonAction::from_code([0x70, 0x01, 0x01]).is_err());
        assert!(ButtonAction::from_code([0x50, 0x0c, 0x00]).is_err());
        assert!(ButtonAction::from_code([0x50, 0x00, 0x00]).is_err());
        assert!(ButtonAction::from_code([0x00, 0x01, 0x00]).is_err());
    }

    #[test]
    fn button_action_cli_aliases() {
        let cases = [
            ("left_click", ButtonAction::LeftClick),
            ("Left", ButtonAction::LeftClick),
            ("rightclick", ButtonAction::RightClick),
            ("middle", ButtonAction::MiddleClick),
            ("backward", ButtonAction::Backward),
            ("forward", ButtonAction::Forward),
            ("dpiloop", ButtonAction::DpiLoop),
            ("dpi+", ButtonAction::DpiPlus),
            ("DPI-", ButtonAction::DpiMinus),
            ("dpilock:800", ButtonAction::DpiLock(800)),
            ("dpi_lock:1200", ButtonAction::DpiLock(1200)),
            ("threeclick", ButtonAction::ThreeClick),
            ("three_click", ButtonAction::ThreeClick),
            ("firekey:50:3", ButtonAction::FireKey { interval: 50, count: 3 }),
            ("fire_key:10:0", ButtonAction::FireKey { interval: 10, count: 0 }),
            ("media:play_pause", ButtonAction::Media(MediaAction::PlayPause)),
            ("media:volume+", ButtonAction::Media(MediaAction::VolumeUp)),
            ("media:next", ButtonAction::Media(MediaAction::Next)),
            ("media:calc", ButtonAction::Media(MediaAction::Calculator)),
            ("shortcut:copy", ButtonAction::Shortcut(ShortcutAction::Copy)),
            ("shortcut:ctrl+c", ButtonAction::Shortcut(ShortcutAction::Copy)),
            ("window:close", ButtonAction::Shortcut(ShortcutAction::CloseWindow)),
            ("window:my_computer", ButtonAction::Shortcut(ShortcutAction::MyComputer)),
            ("switch_effect", ButtonAction::SwitchEffect),
            ("disable", ButtonAction::Disable),
            ("none", ButtonAction::Disable),
        ];
        for (text, expected) in cases {
            assert_eq!(text.parse::<ButtonAction>().unwrap(), expected, "{text}");
        }
        assert!("firekey:4:1".parse::<ButtonAction>().is_err());
        assert!("firekey:50".parse::<ButtonAction>().is_err());
        assert!("dpilock:250".parse::<ButtonAction>().is_err());
        assert!("dpilock".parse::<ButtonAction>().is_err());
        assert!("media:disco".parse::<ButtonAction>().is_err());
        assert!("left_click:1".parse::<ButtonAction>().is_err());
        assert!("unknown".parse::<ButtonAction>().is_err());
    }

    #[test]
    fn format_hex_is_lowercase_66_chars() {
        let p = build_lod_packet(1, 2).unwrap();
        let s = format_hex(&p);
        assert_eq!(s.len(), 66);
        assert!(s
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(
            s,
            "0c0109000101020200000000000000000000000000000000000000000000000000"
        );
    }

    #[test]
    fn full_default_config_packet_sequence() {
        let cfg = Config::default();
        let packets = preview_config_packets(&cfg, SensorKind::Paw3325).unwrap();
        assert_eq!(packets.len(), 14);
        // Sequence bytes 1..=14, in the documented order.
        for (i, p) in packets.iter().enumerate() {
            assert_eq!(p[4], (i + 1) as u8, "packet {i} seq");
            assert_eq!(p[0], 0x0c);
            assert_eq!(p[1], 0x01);
        }
        let expected_cmds = [
            CMD_DPI,
            CMD_DPI_COLORS,
            CMD_POLLING,
            CMD_LIGHTING,
            CMD_LOD,
            CMD_DEBOUNCE,
            CMD_POWERDOWN,
            CMD_MOTION_WAKEUP,
            CMD_BUTTON,
            CMD_BUTTON,
            CMD_BUTTON,
            CMD_BUTTON,
            CMD_BUTTON,
            CMD_BUTTON,
        ];
        for (p, cmd) in packets.iter().zip(expected_cmds) {
            assert_eq!(p[2], cmd);
        }
        assert_eq!(
            hex(&packets[0]),
            "0c010500010112363f09000f0017001f0031003300330033000000000000000000"
        );
        // PAW3395 produces the same configuration with the identity DPI codes.
        let packets39 = preview_config_packets(&cfg, SensorKind::Paw3395).unwrap();
        assert_eq!(
            hex(&packets39[0]),
            "0c010500010112363f13001f002f003f0063007700770077000000000000000000"
        );
        // Sequence byte is packet index + 1; each expected packet is built from
        // its documented prefix and zero-filled to 33 bytes.
        let mut dpi_colors = vec![0x0cu8, 0x01, 0x06, 0x00, 0x02, 0x01, 0x18];
        for c in [
            Rgb::new(0xff, 0x00, 0x00),
            Rgb::new(0x00, 0xff, 0x00),
            Rgb::new(0x00, 0x00, 0xff),
            Rgb::new(0x00, 0xff, 0xff),
            Rgb::new(0xff, 0xff, 0x00),
            Rgb::new(0xff, 0x00, 0xff),
            Rgb::WHITE,
            Rgb::WHITE,
        ] {
            dpi_colors.extend_from_slice(&[c.r, c.g, c.b]);
        }
        assert_eq!(packets[1], zero_padded(&dpi_colors));
        assert_eq!(
            packets[2],
            zero_padded(&[0x0c, 0x01, 0x07, 0x00, 0x03, 0x01, 0x01, 0x02])
        );
        assert_eq!(
            packets[3],
            zero_padded(&[0x0c, 0x01, 0x08, 0x00, 0x04, 0x01, 0x03, 0x01, 0x22, 0x00])
        );
        assert_eq!(
            packets[4],
            zero_padded(&[0x0c, 0x01, 0x09, 0x00, 0x05, 0x01, 0x02, 0x02, 0x00])
        );
        assert_eq!(
            packets[5],
            zero_padded(&[0x0c, 0x01, 0x0a, 0x00, 0x06, 0x01, 0x01, 0x0c])
        );
        assert_eq!(
            packets[6],
            zero_padded(&[0x0c, 0x01, 0x0b, 0x00, 0x07, 0x01, 0x02, 0x06, 0x00])
        );
        assert_eq!(
            packets[7],
            zero_padded(&[0x0c, 0x01, 0x0c, 0x00, 0x08, 0x01, 0x01, 0x01])
        );
        // Wire IDs 0..5: Left, Right, Middle, Backward, Forward, DPI Loop.
        let expected_actions = [
            [0x10, 0x01, 0x00],
            [0x10, 0x02, 0x00],
            [0x10, 0x04, 0x00],
            [0x10, 0x08, 0x00],
            [0x10, 0x10, 0x00],
            [0x40, 0x01, 0x00],
        ];
        for (i, code) in expected_actions.iter().enumerate() {
            let p = &packets[8 + i];
            assert_eq!(p[7], i as u8);
            assert_eq!(&p[8..11], code);
        }
        assert_eq!(packets[8][4], 9);
        assert_eq!(packets[13][4], 14);
    }
}
