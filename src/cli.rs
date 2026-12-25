//! Command-line interface for `inphic-in9`.
//!
//! No subcommand launches the GUI. Every subcommand supports the global
//! `--dry-run` flag, which prints the exact 33-byte hex packets to stdout
//! without opening `/dev/hidraw*` and without touching the config file.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use clap::{Parser, Subcommand};

use crate::config::{default_config_path, display_path, Config};
use crate::hid::{In9Device, In9Error};
use crate::protocol::{
    build_button_packet, build_config_packets, build_debounce_packet, build_dpi_colors_packet,
    build_dpi_packet, build_lighting_packet, build_lod_packet, build_motion_wakeup_packet,
    build_polling_packet, build_powerdown_packet, format_hex, preview_config_packets,
    ButtonAction, ChargingState, LightingMode, PollingRate, Rgb, SensorKind, Seq,
    DPI_STAGE_COUNT, PACKET_LEN,
};

#[derive(Parser, Debug)]
#[command(
    name = "inphic-in9",
    version,
    about = "Local-first Linux configuration tool (GUI + CLI) for the Inphic IN9 gaming mouse",
    long_about = "Local-first Linux configuration tool for the Inphic IN9 gaming mouse \
(248a:5b2e wired / 248a:5b2f 2.4GHz wireless).\n\n\
Run without a subcommand to open the GUI. Every subcommand accepts --dry-run, \
which prints the exact 33-byte hex Feature Report packets to stdout without \
opening /dev/hidraw* or modifying the config file."
)]
pub struct Cli {
    /// Print the 33-byte hex packets instead of opening the device / saving config
    #[arg(long, global = true)]
    pub dry_run: bool,

    /// Path to the TOML config file [default: ~/.config/inphic-in9/config.toml]
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Sensor DPI table: paw3325 or paw3395. Used for --dry-run or to override
    /// live hardware detection; defaults to paw3325 for --dry-run and
    /// auto-detects from cmd 0x20 reply[15] on live hardware when omitted.
    #[arg(long, global = true, value_name = "paw3325|paw3395")]
    pub sensor: Option<SensorKind>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Show connection mode, hidraw path, sensor chip and battery status
    #[command(alias = "battery")]
    Status,

    /// Load config.toml and apply all settings to the mouse
    Apply,

    /// Set the USB polling rate
    SetPolling {
        /// Polling rate in Hz
        #[arg(value_name = "125|250|500|1000")]
        rate: PollingRate,
    },

    /// Set DPI stages, the stage-enable mask and the active stage
    SetDpi {
        /// Active DPI stage, 1..=8 (stored 0-based as active - 1)
        #[arg(long, value_name = "1..8")]
        active: Option<u8>,

        /// Stage-enable bitmask, hex or decimal (e.g. 0x3f, 3f, 63).
        /// Default: enable exactly the stages given on the command line.
        #[arg(long, value_name = "MASK")]
        mask: Option<String>,

        /// DPI values for the selected/detected sensor (PAW3325: 200..=5000
        /// step 100, then 5500, 6000, 6400, 7000, 7500, 8000, 8500, 9000,
        /// 9500, 10000; PAW3395: 50..=26000 step 50), 1..=8 entries.
        /// Remaining stages are padded with the last given value.
        #[arg(value_name = "DPI", required = true, num_args = 1..=8)]
        stages: Vec<u16>,
    },

    /// Set the eight DPI-stage indicator colors (RRGGBB or #RRGGBB)
    SetDpiColors {
        /// 1..=8 colors; missing slots are padded with the last color
        #[arg(value_name = "HEX", required = true, num_args = 1..=8)]
        colors: Vec<Rgb>,
    },

    /// Set the RGB lighting effect and its parameters
    SetLight {
        /// Effect: off, colorful_streaming, breathing, steady, neon, snake,
        /// colorful_steady, flicker, stars_twinkle, wave
        #[arg(value_name = "MODE")]
        mode: LightingMode,

        /// Brightness 0..=3 (GUI shows 1..=4)
        #[arg(long, value_name = "0..3")]
        brightness: Option<u8>,

        /// Speed 0..=3 (GUI shows 1..=4)
        #[arg(long, value_name = "0..3")]
        speed: Option<u8>,

        /// Direction for colorful_streaming: 0 = forward, 1 = reverse
        #[arg(long, value_name = "0|1")]
        direction: Option<u8>,

        /// Comma-separated colors, e.g. ff0000,00ff00.
        /// Applies to breathing (1..=7), steady (1), colorful_steady (1..=7), flicker (1..=2).
        #[arg(long, value_name = "RRGGBB,...")]
        colors: Option<String>,
    },

    /// Set the lift-off distance (LOD) height in millimetres (1 or 2)
    SetLod {
        #[arg(value_name = "1|2")]
        mm: u8,
    },

    /// Set the button debounce time in milliseconds (0..=30)
    SetDebounce {
        #[arg(value_name = "0..30")]
        ms: u8,
    },

    /// Set the sleep timer (3..=10 minutes) and lights-off-on-move option
    SetPowerdown {
        #[arg(value_name = "3..10")]
        minutes: u8,

        /// Turn lighting off while the mouse is moving
        #[arg(long, value_name = "true|false")]
        light_off_on_move: Option<bool>,
    },

    /// Enable or disable motion wake-up
    SetMotionWakeup {
        #[arg(value_name = "on|off")]
        state: OnOff,
    },

    /// Bind a physical button (0..=5 or left/right/middle/backward/forward/dpi)
    /// to an action, e.g. left_click, dpiloop, dpi+, dpilock:800, threeclick,
    /// firekey:50:3, media:play_pause, shortcut:copy, disable
    SetButton {
        #[arg(value_name = "BUTTON")]
        button: ButtonId,

        #[arg(value_name = "ACTION")]
        action: ButtonAction,
    },

    /// Save factory defaults to config.toml and apply them to the mouse
    Reset,
}

impl Cli {
    pub fn effective_config_path(&self) -> PathBuf {
        self.config
            .clone()
            .unwrap_or_else(default_config_path)
    }
}

/// `on`/`off` (also accepts true/false/1/0).
#[derive(Debug, Clone, Copy)]
pub struct OnOff(pub bool);

impl FromStr for OnOff {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "on" | "true" | "1" | "enable" | "enabled" => Ok(Self(true)),
            "off" | "false" | "0" | "disable" | "disabled" => Ok(Self(false)),
            _ => Err(format!("invalid value '{s}' (expected on or off)")),
        }
    }
}

/// Wire button ID 0..=5 or its name (0 Left, 1 Right, 2 Middle, 3 Backward,
/// 4 Forward, 5 DPI).
#[derive(Debug, Clone, Copy)]
pub struct ButtonId(pub u8);

impl fmt::Display for ButtonId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for ButtonId {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let t = s.trim().to_ascii_lowercase();
        let id = match t.as_str() {
            "0" | "left" | "left_click" | "l" => 0,
            "1" | "right" | "r" => 1,
            "2" | "middle" | "wheel" | "m" => 2,
            "3" | "backward" | "back" => 3,
            "4" | "forward" | "fwd" => 4,
            "5" | "dpi" => 5,
            _ => {
                return Err(format!(
                    "invalid button '{s}' (expected 0..=5 or left, right, middle, backward, forward, dpi)"
                ))
            }
        };
        Ok(Self(id))
    }
}

// ---------------------------------------------------------------------------
// Command execution
// ---------------------------------------------------------------------------

pub fn run_command(
    cmd: Commands,
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
) -> Result<(), In9Error> {
    match cmd {
        Commands::Status => status(),
        Commands::Apply => apply(dry_run, sensor, config_path),
        Commands::SetPolling { rate } => set_polling(dry_run, sensor, config_path, rate),
        Commands::SetDpi {
            active,
            mask,
            stages,
        } => set_dpi(dry_run, sensor, config_path, active, mask.as_deref(), &stages),
        Commands::SetDpiColors { colors } => set_dpi_colors(dry_run, sensor, config_path, &colors),
        Commands::SetLight {
            mode,
            brightness,
            speed,
            direction,
            colors,
        } => set_light(
            dry_run,
            sensor,
            config_path,
            mode,
            brightness,
            speed,
            direction,
            colors.as_deref(),
        ),
        Commands::SetLod { mm } => set_lod(dry_run, sensor, config_path, mm),
        Commands::SetDebounce { ms } => set_debounce(dry_run, sensor, config_path, ms),
        Commands::SetPowerdown {
            minutes,
            light_off_on_move,
        } => set_powerdown(dry_run, sensor, config_path, minutes, light_off_on_move),
        Commands::SetMotionWakeup { state } => {
            set_motion_wakeup(dry_run, sensor, config_path, state.0)
        }
        Commands::SetButton { button, action } => {
            set_button(dry_run, sensor, config_path, button.0, action)
        }
        Commands::Reset => reset(dry_run, sensor, config_path),
    }
}

fn status() -> Result<(), In9Error> {
    let mut dev = In9Device::open()?;
    let mode = dev.mode();
    let path = dev.path_display();
    dev.handshake()?;
    let info = dev.query_battery()?;

    println!("Device:    Inphic IN9");
    println!("Mode:      {} ({})", mode.label(), mode.usb_id());
    println!("Path:      {path}");
    println!("Sensor:    {} [0x{:02X}]", info.sensor_label(), info.sensor_id);
    println!("Battery:   {}%", info.battery_pct);
    println!(
        "Charging:  {}",
        match info.charging {
            ChargingState::Normal => "not charging".to_string(),
            ChargingState::Charging => "charging".to_string(),
            ChargingState::Complete => "charging complete (100%)".to_string(),
            ChargingState::Other(b) => format!("unknown (status byte 0x{b:02X})"),
        }
    );
    if info.m909_flag {
        println!("Power:     M909 charging/power-notify flag set");
    }
    Ok(())
}

fn load_for_update(path: &Path) -> Result<Config, In9Error> {
    Ok(Config::load(path)?.unwrap_or_default())
}

/// Common commit path for all mutating commands.
///
/// - `--dry-run`: builds packets with a fresh sequence starting at 1 and
///   prints one lowercase 66-char hex packet per line. No device is opened and
///   no config file is written. Uses `--sensor` if given, else PAW3325.
/// - Otherwise: opens the device, performs the handshake, detects the live
///   sensor via `query_battery()` unless `--sensor` overrides it, saves
///   `new_cfg` (if any), then sends all packets using the device's sequence
///   counter.
fn commit<F>(
    dry_run: bool,
    sensor_override: Option<SensorKind>,
    new_cfg: Option<&Config>,
    config_path: &Path,
    build: F,
) -> Result<(), In9Error>
where
    F: FnOnce(&mut Seq, SensorKind) -> Result<Vec<[u8; PACKET_LEN]>, String>,
{
    if dry_run {
        let sensor = sensor_override.unwrap_or(SensorKind::Paw3325);
        if let Some(cfg) = new_cfg {
            cfg.validate_for_sensor(sensor)?;
        }
        let mut seq = Seq::default();
        let packets = build(&mut seq, sensor).map_err(In9Error::Config)?;
        return print_packet_hexes(&packets);
    }

    let mut dev = In9Device::open()?;
    dev.handshake()?;
    let sensor = match sensor_override {
        Some(sensor) => sensor,
        None => dev.detect_sensor()?,
    };
    if let Some(cfg) = new_cfg {
        cfg.validate_for_sensor(sensor)?;
        cfg.save(config_path)?;
        println!("Saved {}", display_path(config_path));
    }
    let count = dev.apply_with(|seq| build(seq, sensor))?;
    println!(
        "Applied {count} packet{} to {} ({}).",
        if count == 1 { "" } else { "s" },
        dev.path_display(),
        dev.mode().label()
    );
    Ok(())
}

/// Prints one lowercase 66-character hex packet per line. A closed pipe
/// (e.g. `inphic-in9 --dry-run apply | head`) is treated as a clean stop.
fn print_packet_hexes(packets: &[[u8; PACKET_LEN]]) -> Result<(), In9Error> {
    use std::io::Write;
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    for pkt in packets {
        if let Err(e) = writeln!(out, "{}", format_hex(pkt)) {
            if e.kind() == std::io::ErrorKind::BrokenPipe {
                return Ok(());
            }
            return Err(In9Error::Config(format!(
                "failed to write packets to stdout: {e}"
            )));
        }
    }
    if let Err(e) = out.flush() {
        if e.kind() == std::io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(In9Error::Config(format!(
            "failed to write packets to stdout: {e}"
        )));
    }
    Ok(())
}

fn apply(
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
) -> Result<(), In9Error> {
    let cfg = match Config::load(config_path)? {
        Some(cfg) => cfg,
        None => {
            eprintln!(
                "note: no config file at {}; using factory defaults",
                display_path(config_path)
            );
            Config::default()
        }
    };
    cfg.validate()?;
    commit(dry_run, sensor, None, config_path, |seq, sensor| {
        build_config_packets(&cfg, seq, sensor)
    })
}

fn reset(
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
) -> Result<(), In9Error> {
    let cfg = Config::reset_defaults();
    cfg.validate()?;
    commit(dry_run, sensor, Some(&cfg), config_path, |seq, sensor| {
        build_config_packets(&cfg, seq, sensor)
    })
}

fn set_polling(
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
    rate: PollingRate,
) -> Result<(), In9Error> {
    let mut cfg = load_for_update(config_path)?;
    cfg.polling_rate = rate;
    cfg.validate()?;
    commit(dry_run, sensor, Some(&cfg), config_path, |seq, _sensor| {
        Ok(vec![build_polling_packet(seq.next(), rate)])
    })
}

/// Parses a stage-enable mask given as decimal (`63`) or hex (`0x3f`, `3f`).
/// Strings containing a non-digit (or a `0x` prefix) are parsed as hex;
/// all-digit strings without a prefix are parsed as decimal.
pub fn parse_stage_mask(s: &str) -> Result<u8, In9Error> {
    let raw = s.trim();
    let (digits, prefixed) = match raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        Some(rest) => (rest, true),
        None => (raw, false),
    };
    if digits.is_empty() {
        return Err(In9Error::Config(format!("invalid stage mask '{s}'")));
    }
    let value: u32 = if prefixed || !digits.chars().all(|c| c.is_ascii_digit()) {
        u32::from_str_radix(digits, 16)
            .map_err(|_| In9Error::Config(format!("invalid stage mask '{s}'")))?
    } else {
        digits
            .parse::<u32>()
            .map_err(|_| In9Error::Config(format!("invalid stage mask '{s}'")))?
    };
    if value == 0 || value > 0xff {
        return Err(In9Error::Config(format!(
            "stage mask '{s}' = 0x{value:02x} is out of range (expected 1..=0xff, at least one stage enabled)"
        )));
    }
    Ok(value as u8)
}

fn set_dpi(
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
    active: Option<u8>,
    mask: Option<&str>,
    stages: &[u16],
) -> Result<(), In9Error> {
    if stages.is_empty() || stages.len() > DPI_STAGE_COUNT {
        return Err(In9Error::Config(format!(
            "expected 1..=8 DPI values, got {}",
            stages.len()
        )));
    }

    let mut cfg = load_for_update(config_path)?;
    let n = stages.len();
    let last = *stages.last().expect("non-empty stages");
    let mut new_stages = [last; DPI_STAGE_COUNT];
    new_stages[..n].copy_from_slice(stages);
    cfg.dpi_stages = new_stages;

    cfg.dpi_enabled = match mask {
        Some(m) => {
            let m = parse_stage_mask(m)?;
            std::array::from_fn(|i| (m & (1 << i)) != 0)
        }
        None => std::array::from_fn(|i| i < n),
    };

    if let Some(active) = active {
        if !(1..=8).contains(&active) {
            return Err(In9Error::Config(format!(
                "--active {active} is out of range (expected 1..=8)"
            )));
        }
        cfg.active_dpi_stage = active - 1;
    } else if !cfg.dpi_enabled[cfg.active_dpi_stage as usize] {
        // Keep the command ergonomic: if the previously active stage is no
        // longer enabled and the user did not pin --active, fall back to the
        // highest enabled stage.
        cfg.active_dpi_stage = cfg
            .dpi_enabled
            .iter()
            .rposition(|on| *on)
            .unwrap_or(0) as u8;
    }

    cfg.validate()?;
    let stages_out = cfg.dpi_stages;
    let enabled_out = cfg.dpi_enabled;
    let active_out = cfg.active_dpi_stage;
    commit(dry_run, sensor, Some(&cfg), config_path, |seq, sensor| {
        Ok(vec![build_dpi_packet(
            seq.next(),
            &stages_out,
            &enabled_out,
            active_out,
            sensor,
        )?])
    })
}

fn set_dpi_colors(
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
    colors: &[Rgb],
) -> Result<(), In9Error> {
    if colors.is_empty() || colors.len() > DPI_STAGE_COUNT {
        return Err(In9Error::Config(format!(
            "expected 1..=8 colors, got {}",
            colors.len()
        )));
    }
    let mut cfg = load_for_update(config_path)?;
    let last = *colors.last().expect("non-empty colors");
    cfg.dpi_colors = [last; DPI_STAGE_COUNT];
    cfg.dpi_colors[..colors.len()].copy_from_slice(colors);
    cfg.validate()?;
    let out = cfg.dpi_colors;
    commit(dry_run, sensor, Some(&cfg), config_path, |seq, _sensor| {
        Ok(vec![build_dpi_colors_packet(seq.next(), &out)])
    })
}

fn parse_color_list(s: &str) -> Result<Vec<Rgb>, In9Error> {
    let mut out = Vec::new();
    for part in s.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        out.push(part.parse::<Rgb>().map_err(In9Error::Config)?);
    }
    if out.is_empty() {
        return Err(In9Error::Config(
            "--colors needs at least one RRGGBB value".to_string(),
        ));
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn set_light(
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
    mode: LightingMode,
    brightness: Option<u8>,
    speed: Option<u8>,
    direction: Option<u8>,
    colors: Option<&str>,
) -> Result<(), In9Error> {
    let mut cfg = load_for_update(config_path)?;
    cfg.lighting.mode = mode;
    if let Some(b) = brightness {
        if b > 3 {
            return Err(In9Error::Config(format!(
                "--brightness {b} is out of range (expected 0..=3; GUI shows 1..=4)"
            )));
        }
        cfg.lighting.brightness = b;
    }
    if let Some(s) = speed {
        if s > 3 {
            return Err(In9Error::Config(format!(
                "--speed {s} is out of range (expected 0..=3; GUI shows 1..=4)"
            )));
        }
        cfg.lighting.speed = s;
    }
    if let Some(d) = direction {
        if d > 1 {
            return Err(In9Error::Config(format!(
                "--direction {d} is out of range (expected 0 = forward or 1 = reverse)"
            )));
        }
        cfg.lighting.direction = d;
    }

    if let Some(raw) = colors {
        let parsed = parse_color_list(raw)?;
        match mode {
            LightingMode::Breathing => {
                if parsed.len() > 7 {
                    return Err(In9Error::Config(format!(
                        "breathing accepts 1..=7 colors, got {}",
                        parsed.len()
                    )));
                }
                cfg.lighting.breathing.colors = parsed;
            }
            LightingMode::Steady => {
                cfg.lighting.steady.color = parsed[0];
                if parsed.len() > 1 {
                    eprintln!("note: steady uses a single color; extra colors were ignored");
                }
            }
            LightingMode::Flicker => {
                cfg.lighting.flicker.colors = match parsed.len() {
                    1 => [parsed[0], parsed[0]],
                    2 => [parsed[0], parsed[1]],
                    n => {
                        return Err(In9Error::Config(format!(
                            "flicker accepts 1..=2 colors, got {n}"
                        )))
                    }
                };
            }
            LightingMode::ColorfulSteady => {
                if parsed.len() > 7 {
                    return Err(In9Error::Config(format!(
                        "colorful_steady accepts 1..=7 colors, got {}",
                        parsed.len()
                    )));
                }
                cfg.lighting.colorful_steady.colors = [Rgb::WHITE; 7];
                cfg.lighting.colorful_steady.colors[..parsed.len()].copy_from_slice(&parsed);
            }
            _ => {
                eprintln!(
                    "note: the '{}' effect has no custom colors; --colors was ignored",
                    mode.label()
                );
            }
        }
    }

    cfg.validate()?;
    let light = cfg.lighting.clone();
    commit(dry_run, sensor, Some(&cfg), config_path, |seq, _sensor| {
        let colors = light.colors_for_mode();
        Ok(vec![build_lighting_packet(
            seq.next(),
            light.mode,
            light.brightness,
            light.speed,
            light.direction,
            &colors,
        )?])
    })
}

fn set_lod(
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
    mm: u8,
) -> Result<(), In9Error> {
    let mut cfg = load_for_update(config_path)?;
    cfg.lod_mm = mm;
    build_lod_packet(1, mm).map_err(In9Error::Config)?;
    cfg.validate()?;
    commit(dry_run, sensor, Some(&cfg), config_path, |seq, _sensor| {
        Ok(vec![build_lod_packet(seq.next(), mm)?])
    })
}

fn set_debounce(
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
    ms: u8,
) -> Result<(), In9Error> {
    let mut cfg = load_for_update(config_path)?;
    cfg.debounce_ms = ms;
    build_debounce_packet(1, ms).map_err(In9Error::Config)?;
    cfg.validate()?;
    commit(dry_run, sensor, Some(&cfg), config_path, |seq, _sensor| {
        Ok(vec![build_debounce_packet(seq.next(), ms)?])
    })
}

fn set_powerdown(
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
    minutes: u8,
    light_off_on_move: Option<bool>,
) -> Result<(), In9Error> {
    let mut cfg = load_for_update(config_path)?;
    cfg.powerdown_min = minutes;
    if let Some(v) = light_off_on_move {
        cfg.lights_off_on_move = v;
    }
    build_powerdown_packet(1, minutes, cfg.lights_off_on_move).map_err(In9Error::Config)?;
    cfg.validate()?;
    let light_off = cfg.lights_off_on_move;
    commit(dry_run, sensor, Some(&cfg), config_path, |seq, _sensor| {
        Ok(vec![build_powerdown_packet(
            seq.next(),
            minutes,
            light_off,
        )?])
    })
}

fn set_motion_wakeup(
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
    enabled: bool,
) -> Result<(), In9Error> {
    let mut cfg = load_for_update(config_path)?;
    cfg.motion_wakeup = enabled;
    cfg.validate()?;
    commit(dry_run, sensor, Some(&cfg), config_path, |seq, _sensor| {
        Ok(vec![build_motion_wakeup_packet(seq.next(), enabled)])
    })
}

fn set_button(
    dry_run: bool,
    sensor: Option<SensorKind>,
    config_path: &Path,
    button: u8,
    action: ButtonAction,
) -> Result<(), In9Error> {
    let mut cfg = load_for_update(config_path)?;
    if !cfg.buttons.set(button, action) {
        return Err(In9Error::Config(format!(
            "button id {button} is out of range (expected 0..=5)"
        )));
    }
    // Validates the action parameters and the Left Click safeguard.
    cfg.validate()?;
    commit(dry_run, sensor, Some(&cfg), config_path, |seq, _sensor| {
        Ok(vec![build_button_packet(seq.next(), button, action)?])
    })
}

/// Preview helper used by tests: all packets for `cfg` starting at seq 1.
#[allow(dead_code)]
pub fn preview_packets_for(
    cfg: &Config,
    sensor: SensorKind,
) -> Result<Vec<[u8; PACKET_LEN]>, String> {
    preview_config_packets(cfg, sensor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_global_flags_before_and_after_subcommand() {
        let cli = Cli::try_parse_from(["inphic-in9", "--dry-run", "apply"]).unwrap();
        assert!(cli.dry_run);
        assert!(matches!(cli.command, Some(Commands::Apply)));

        let cli = Cli::try_parse_from(["inphic-in9", "apply", "--dry-run"]).unwrap();
        assert!(cli.dry_run);
        assert!(matches!(cli.command, Some(Commands::Apply)));

        let cli = Cli::try_parse_from([
            "inphic-in9",
            "--config",
            "/tmp/x.toml",
            "set-lod",
            "1",
            "--dry-run",
        ])
        .unwrap();
        assert!(cli.dry_run);
        assert_eq!(cli.effective_config_path(), PathBuf::from("/tmp/x.toml"));
        assert!(matches!(cli.command, Some(Commands::SetLod { mm: 1 })));
    }

    #[test]
    fn cli_no_subcommand_is_gui_mode() {
        let cli = Cli::try_parse_from(["inphic-in9"]).unwrap();
        assert!(cli.command.is_none());
        assert!(!cli.dry_run);
        assert!(!cli.effective_config_path().as_os_str().is_empty());
    }

    #[test]
    fn cli_parses_all_subcommands() {
        let ok = |args: &[&str]| Cli::try_parse_from(args).unwrap().command.unwrap();

        assert!(matches!(ok(&["inphic-in9", "status"]), Commands::Status));
        assert!(matches!(ok(&["inphic-in9", "battery"]), Commands::Status));
        assert!(matches!(
            ok(&["inphic-in9", "set-polling", "1000"]),
            Commands::SetPolling { rate: PollingRate::Hz1000 }
        ));
        assert!(Cli::try_parse_from(["inphic-in9", "set-polling", "333"]).is_err());

        match ok(&["inphic-in9", "set-dpi", "--active", "3", "--mask", "3f", "800", "1600"]) {
            Commands::SetDpi { active, mask, stages } => {
                assert_eq!(active, Some(3));
                assert_eq!(mask.as_deref(), Some("3f"));
                assert_eq!(stages, vec![800, 1600]);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(Cli::try_parse_from(["inphic-in9", "set-dpi"]).is_err());
        assert!(Cli::try_parse_from([
            "inphic-in9", "set-dpi", "1", "2", "3", "4", "5", "6", "7", "8", "9"
        ])
        .is_err());

        match ok(&["inphic-in9", "set-dpi-colors", "ff0000", "#00ff00"]) {
            Commands::SetDpiColors { colors } => {
                assert_eq!(colors, vec![Rgb::new(255, 0, 0), Rgb::new(0, 255, 0)]);
            }
            other => panic!("unexpected {other:?}"),
        }

        match ok(&[
            "inphic-in9", "set-light", "breathing", "--brightness", "2", "--speed", "3",
            "--colors", "ff0000,00ff00",
        ]) {
            Commands::SetLight { mode, brightness, speed, direction, colors } => {
                assert_eq!(mode, LightingMode::Breathing);
                assert_eq!(brightness, Some(2));
                assert_eq!(speed, Some(3));
                assert_eq!(direction, None);
                assert_eq!(colors.as_deref(), Some("ff0000,00ff00"));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(
            ok(&["inphic-in9", "set-light", "off"]),
            Commands::SetLight { mode: LightingMode::Off, .. }
        ));

        assert!(matches!(ok(&["inphic-in9", "set-lod", "1"]), Commands::SetLod { mm: 1 }));
        assert!(matches!(
            ok(&["inphic-in9", "set-debounce", "30"]),
            Commands::SetDebounce { ms: 30 }
        ));
        match ok(&["inphic-in9", "set-powerdown", "9", "--light-off-on-move", "true"]) {
            Commands::SetPowerdown { minutes, light_off_on_move } => {
                assert_eq!(minutes, 9);
                assert_eq!(light_off_on_move, Some(true));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(Cli::try_parse_from([
            "inphic-in9", "set-powerdown", "9", "--light-off-on-move", "maybe"
        ])
        .is_err());
        assert!(matches!(
            ok(&["inphic-in9", "set-motion-wakeup", "on"]),
            Commands::SetMotionWakeup { state: OnOff(true) }
        ));
        assert!(matches!(
            ok(&["inphic-in9", "set-motion-wakeup", "off"]),
            Commands::SetMotionWakeup { state: OnOff(false) }
        ));
        match ok(&["inphic-in9", "set-button", "forward", "firekey:50:3"]) {
            Commands::SetButton { button, action } => {
                assert_eq!(button.0, 4);
                assert_eq!(action, ButtonAction::FireKey { interval: 50, count: 3 });
            }
            other => panic!("unexpected {other:?}"),
        }
        match ok(&["inphic-in9", "set-button", "0", "disable"]) {
            Commands::SetButton { button, action } => {
                assert_eq!(button.0, 0);
                assert_eq!(action, ButtonAction::Disable);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(ok(&["inphic-in9", "reset"]), Commands::Reset));
        assert!(Cli::try_parse_from(["inphic-in9", "set-button", "9", "disable"]).is_err());
        assert!(Cli::try_parse_from(["inphic-in9", "set-button", "1", "bogus"]).is_err());
    }

    #[test]
    fn button_names_and_ids() {
        assert_eq!("left".parse::<ButtonId>().unwrap().0, 0);
        assert_eq!("right".parse::<ButtonId>().unwrap().0, 1);
        assert_eq!("middle".parse::<ButtonId>().unwrap().0, 2);
        assert_eq!("backward".parse::<ButtonId>().unwrap().0, 3);
        assert_eq!("forward".parse::<ButtonId>().unwrap().0, 4);
        assert_eq!("dpi".parse::<ButtonId>().unwrap().0, 5);
        assert_eq!("0".parse::<ButtonId>().unwrap().0, 0);
        assert_eq!("5".parse::<ButtonId>().unwrap().0, 5);
        assert!("6".parse::<ButtonId>().is_err());
        assert!("left_click".parse::<ButtonAction>().is_ok());
    }

    #[test]
    fn stage_mask_parsing() {
        assert_eq!(parse_stage_mask("0x3f").unwrap(), 0x3f);
        assert_eq!(parse_stage_mask("0X3F").unwrap(), 0x3f);
        assert_eq!(parse_stage_mask("3f").unwrap(), 0x3f);
        assert_eq!(parse_stage_mask("63").unwrap(), 63);
        assert_eq!(parse_stage_mask("ff").unwrap(), 0xff);
        assert_eq!(parse_stage_mask(" 0x01 ").unwrap(), 0x01);
        assert_eq!(parse_stage_mask("0x10").unwrap(), 0x10);
        assert!(parse_stage_mask("0").is_err());
        assert!(parse_stage_mask("0x0").is_err());
        assert!(parse_stage_mask("256").is_err());
        assert!(parse_stage_mask("0x100").is_err());
        assert!(parse_stage_mask("zz").is_err());
        assert!(parse_stage_mask("").is_err());
        assert!(parse_stage_mask("0x").is_err());
    }

    #[test]
    fn color_list_parsing() {
        let c = parse_color_list("ff0000, #00FF00 ,0000ff").unwrap();
        assert_eq!(c, vec![Rgb::new(255, 0, 0), Rgb::new(0, 255, 0), Rgb::new(0, 0, 255)]);
        assert!(parse_color_list("").is_err());
        assert!(parse_color_list("ff0000,zzz").is_err());
    }

    #[test]
    fn on_off_parsing() {
        assert!(OnOff::from_str("on").unwrap().0);
        assert!(OnOff::from_str("TRUE").unwrap().0);
        assert!(!OnOff::from_str("off").unwrap().0);
        assert!(!OnOff::from_str("0").unwrap().0);
        assert!(OnOff::from_str("maybe").is_err());
    }

    #[test]
    fn preview_packets_helper_matches_protocol_defaults() {
        let packets = preview_packets_for(&Config::default(), SensorKind::Paw3325).unwrap();
        assert_eq!(packets.len(), 14);
        assert_eq!(
            format_hex(&packets[0]),
            "0c010500010112363f09000f0017001f0031003300330033000000000000000000"
        );
        let packets39 = preview_packets_for(&Config::default(), SensorKind::Paw3395).unwrap();
        assert_eq!(packets39.len(), 14);
        assert_eq!(
            format_hex(&packets39[0]),
            "0c010500010112363f13001f002f003f0063007700770077000000000000000000"
        );
    }

    #[test]
    fn cli_parses_sensor_override() {
        let cli =
            Cli::try_parse_from(["inphic-in9", "--dry-run", "--sensor", "paw3325", "apply"])
                .unwrap();
        assert_eq!(cli.sensor, Some(SensorKind::Paw3325));
        let cli =
            Cli::try_parse_from(["inphic-in9", "apply", "--sensor", "paw3395"]).unwrap();
        assert_eq!(cli.sensor, Some(SensorKind::Paw3395));
        let cli = Cli::try_parse_from(["inphic-in9", "apply"]).unwrap();
        assert_eq!(cli.sensor, None);
        assert!(Cli::try_parse_from(["inphic-in9", "--sensor", "paw3311", "apply"]).is_err());
    }
}
