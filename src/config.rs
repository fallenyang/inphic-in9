//! Plain-text TOML configuration for the Inphic IN9.
//!
//! The config file lives at `$XDG_CONFIG_HOME/inphic-in9/config.toml`
//! (default `~/.config/inphic-in9/config.toml`) and can be overridden on the
//! command line with `--config <PATH>`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::hid::In9Error;
use crate::protocol::{
    self, ButtonAction, LightingMode, PollingRate, Rgb, SensorKind, BUTTON_COUNT,
    DEBOUNCE_MAX_MS, DPI_STAGE_COUNT, POWERDOWN_MAX_MINUTES, POWERDOWN_MIN_MINUTES,
};

// ---------------------------------------------------------------------------
// Lighting sub-tables
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BreathingConfig {
    /// 1..=7 colors (`L[3] = N`, followed by `N` RGB triples).
    pub colors: Vec<Rgb>,
}

impl Default for BreathingConfig {
    fn default() -> Self {
        Self {
            colors: vec![
                Rgb::new(0x3b, 0x82, 0xf6),
                Rgb::new(0xa8, 0x55, 0xf7),
                Rgb::new(0xec, 0x48, 0x99),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SteadyConfig {
    pub color: Rgb,
}

impl Default for SteadyConfig {
    fn default() -> Self {
        Self { color: Rgb::BLUE }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlickerConfig {
    /// Exactly two colors (fixed slots `L[3..5]` and `L[6..8]`).
    pub colors: [Rgb; 2],
}

impl Default for FlickerConfig {
    fn default() -> Self {
        Self {
            colors: [Rgb::BLUE, Rgb::new(0xf5, 0x9e, 0x0b)],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorfulSteadyConfig {
    /// Seven fixed color slots (`L[0] = 23`); missing entries are sent as black.
    pub colors: [Rgb; 7],
}

impl Default for ColorfulSteadyConfig {
    fn default() -> Self {
        Self {
            colors: [
                Rgb::new(0xff, 0x00, 0x00),
                Rgb::new(0xff, 0x7f, 0x00),
                Rgb::new(0xff, 0xff, 0x00),
                Rgb::new(0x00, 0xff, 0x00),
                Rgb::new(0x00, 0xff, 0xff),
                Rgb::new(0x4f, 0x46, 0xe5),
                Rgb::new(0xa8, 0x55, 0xf7),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightingConfig {
    pub mode: LightingMode,
    /// Raw protocol value 0..=3 (the GUI displays `brightness + 1`, i.e. 1..=4).
    pub brightness: u8,
    /// Raw protocol value 0..=3 (the GUI displays `speed + 1`, i.e. 1..=4).
    pub speed: u8,
    /// 0 = forward, 1 = reverse. Only used by `colorful_streaming`.
    pub direction: u8,
    pub breathing: BreathingConfig,
    pub steady: SteadyConfig,
    pub flicker: FlickerConfig,
    pub colorful_steady: ColorfulSteadyConfig,
}

impl Default for LightingConfig {
    fn default() -> Self {
        // default0.psf: Lighting1ModeValue=010000, speed[1]=1, brightness[1]=1,
        // direction[1]=0 -> L block 03 01 22 00.
        Self {
            mode: LightingMode::ColorfulStreaming,
            brightness: 1,
            speed: 1,
            direction: 0,
            breathing: BreathingConfig::default(),
            steady: SteadyConfig::default(),
            flicker: FlickerConfig::default(),
            colorful_steady: ColorfulSteadyConfig::default(),
        }
    }
}

impl LightingConfig {
    /// The RGB colors that apply to the currently selected mode, in wire order.
    pub fn colors_for_mode(&self) -> Vec<Rgb> {
        match self.mode {
            LightingMode::Breathing => self.breathing.colors.clone(),
            LightingMode::Steady => vec![self.steady.color],
            LightingMode::ColorfulSteady => self.colorful_steady.colors.to_vec(),
            LightingMode::Flicker => self.flicker.colors.to_vec(),
            _ => Vec::new(),
        }
    }

    pub fn is_on(&self) -> bool {
        self.mode != LightingMode::Off
    }
}

// ---------------------------------------------------------------------------
// Button bindings
// ---------------------------------------------------------------------------

/// The six physical buttons in transmitted wire-ID order (0..=5).
///
/// Wire ID 3 is Backward and wire ID 4 is Forward, exactly as the vendor exe
/// transmits them after swapping profile slots 3 and 4.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ButtonsConfig {
    pub left: ButtonAction,
    pub right: ButtonAction,
    pub middle: ButtonAction,
    pub backward: ButtonAction,
    pub forward: ButtonAction,
    pub dpi: ButtonAction,
}

impl Default for ButtonsConfig {
    fn default() -> Self {
        // default0.psf: Key0=100100, Key1=100200, Key2=100400, Key4=100800
        // (wire ID 3 Backward), Key3=101000 (wire ID 4 Forward), Key5=400100.
        Self {
            left: ButtonAction::LeftClick,
            right: ButtonAction::RightClick,
            middle: ButtonAction::MiddleClick,
            backward: ButtonAction::Backward,
            forward: ButtonAction::Forward,
            dpi: ButtonAction::DpiLoop,
        }
    }
}

/// Display names in wire-ID order: 0 Left, 1 Right, 2 Middle, 3 Backward,
/// 4 Forward, 5 DPI.
pub const BUTTON_LABELS: [&str; BUTTON_COUNT] =
    ["Left", "Right", "Middle", "Backward", "Forward", "DPI"];

impl ButtonsConfig {
    pub fn as_wire(&self) -> [ButtonAction; BUTTON_COUNT] {
        [
            self.left,
            self.right,
            self.middle,
            self.backward,
            self.forward,
            self.dpi,
        ]
    }

    #[allow(dead_code)] // symmetric constructor, exercised by unit tests
    pub fn from_wire(actions: [ButtonAction; BUTTON_COUNT]) -> Self {
        Self {
            left: actions[0],
            right: actions[1],
            middle: actions[2],
            backward: actions[3],
            forward: actions[4],
            dpi: actions[5],
        }
    }

    pub fn get(&self, wire_id: u8) -> Option<ButtonAction> {
        self.as_wire().get(wire_id as usize).copied()
    }

    /// Sets the action for a wire ID; returns `false` if the ID is out of range.
    pub fn set(&mut self, wire_id: u8, action: ButtonAction) -> bool {
        match wire_id {
            0 => self.left = action,
            1 => self.right = action,
            2 => self.middle = action,
            3 => self.backward = action,
            4 => self.forward = action,
            5 => self.dpi = action,
            _ => return false,
        }
        true
    }

    /// Safeguard: at least one button must stay bound to Left Click.
    pub fn has_left_click(&self) -> bool {
        self.as_wire().contains(&ButtonAction::LeftClick)
    }
}

// ---------------------------------------------------------------------------
// Top-level configuration
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub polling_rate: PollingRate,
    /// 0-based active DPI stage (0..=7). Must be an enabled stage.
    pub active_dpi_stage: u8,
    /// Eight DPI stages in DPI units (sensor-dependent: PAW3325 200..=10000
    /// discrete table, PAW3395 50..=26000 step 50).
    pub dpi_stages: [u16; DPI_STAGE_COUNT],
    pub dpi_enabled: [bool; DPI_STAGE_COUNT],
    pub dpi_colors: [Rgb; DPI_STAGE_COUNT],
    pub lighting: LightingConfig,
    pub lod_mm: u8,
    pub debounce_ms: u8,
    pub powerdown_min: u8,
    pub lights_off_on_move: bool,
    pub motion_wakeup: bool,
    pub buttons: ButtonsConfig,
}

impl Default for Config {
    fn default() -> Self {
        // Factory default: default0.psf values + built-in firmware defaults.
        Self {
            polling_rate: PollingRate::Hz500,
            active_dpi_stage: 2,
            // default0.psf XYSetting indices [08,0E,16,1E,30,32,32,32] decoded
            // through the verified PAW3325 (0x25) table -> wire codes
            // [09,0F,17,1F,31,33,33,33] -> 1000..6000 DPI.
            dpi_stages: [1000, 1600, 2400, 3200, 5000, 6000, 6000, 6000],
            dpi_enabled: [true, true, true, true, true, true, false, false],
            dpi_colors: [
                Rgb::new(0xff, 0x00, 0x00),
                Rgb::new(0x00, 0xff, 0x00),
                Rgb::new(0x00, 0x00, 0xff),
                Rgb::new(0x00, 0xff, 0xff),
                Rgb::new(0xff, 0xff, 0x00),
                Rgb::new(0xff, 0x00, 0xff),
                Rgb::new(0xff, 0xff, 0xff),
                Rgb::new(0xff, 0xff, 0xff),
            ],
            lighting: LightingConfig::default(),
            lod_mm: 2,
            debounce_ms: protocol::DEBOUNCE_DEFAULT_MS,
            powerdown_min: protocol::POWERDOWN_DEFAULT_MINUTES,
            lights_off_on_move: false,
            motion_wakeup: true,
            buttons: ButtonsConfig::default(),
        }
    }
}

impl Config {
    /// Returns the factory default configuration (equivalent to `default0.psf`).
    pub fn reset_defaults() -> Self {
        Self::default()
    }

    /// Validates every field using the union of known sensor DPI tables, so a
    /// config can be saved or loaded before the sensor is auto-detected.
    pub fn validate(&self) -> Result<(), In9Error> {
        self.validate_impl(None)
    }

    /// Validates every field against a specific detected/selected sensor.
    pub fn validate_for_sensor(&self, sensor: SensorKind) -> Result<(), In9Error> {
        self.validate_impl(Some(sensor))
    }

    fn validate_impl(&self, sensor: Option<SensorKind>) -> Result<(), In9Error> {
        let err = |msg: String| In9Error::Config(msg);

        if self.active_dpi_stage as usize >= DPI_STAGE_COUNT {
            return Err(err(format!(
                "active_dpi_stage {} is out of range (expected 0..=7)",
                self.active_dpi_stage
            )));
        }
        if !self.dpi_enabled.iter().any(|on| *on) {
            return Err(err(
                "at least one DPI stage must be enabled".to_string(),
            ));
        }
        if !self.dpi_enabled[self.active_dpi_stage as usize] {
            return Err(err(format!(
                "active DPI stage {} is disabled by dpi_enabled (enable it or choose an enabled stage)",
                self.active_dpi_stage + 1
            )));
        }
        for (i, dpi) in self.dpi_stages.iter().enumerate() {
            match sensor {
                Some(s) => {
                    if let Err(e) = s.validate_dpi(*dpi) {
                        return Err(err(format!("dpi_stages[{}]: {e}", i + 1)));
                    }
                }
                None => {
                    if !(SensorKind::Paw3325.is_valid_dpi(*dpi)
                        || SensorKind::Paw3395.is_valid_dpi(*dpi))
                    {
                        return Err(err(format!(
                            "dpi_stages[{}] = {dpi} is invalid: expected a value valid for PAW3325 (200..=5000 in steps of 100, then 5500, 6000, 6400, 7000, 7500, 8000, 8500, 9000, 9500, 10000) or PAW3395 (50..=26000 in steps of 50)",
                            i + 1
                        )));
                    }
                }
            }
        }

        if self.lod_mm != 1 && self.lod_mm != 2 {
            return Err(err(format!(
                "lod_mm = {} is invalid (expected 1 or 2)",
                self.lod_mm
            )));
        }
        if self.debounce_ms > DEBOUNCE_MAX_MS {
            return Err(err(format!(
                "debounce_ms = {} is out of range (0..={DEBOUNCE_MAX_MS})",
                self.debounce_ms
            )));
        }
        if !(POWERDOWN_MIN_MINUTES..=POWERDOWN_MAX_MINUTES).contains(&self.powerdown_min) {
            return Err(err(format!(
                "powerdown_min = {} is out of range ({POWERDOWN_MIN_MINUTES}..={POWERDOWN_MAX_MINUTES})",
                self.powerdown_min
            )));
        }

        // Lighting parameters (mirrors the checks in build_lighting_packet).
        let l = &self.lighting;
        if l.brightness > 3 {
            return Err(err(format!(
                "lighting.brightness = {} is out of range (0..=3)",
                l.brightness
            )));
        }
        if l.speed > 3 {
            return Err(err(format!(
                "lighting.speed = {} is out of range (0..=3)",
                l.speed
            )));
        }
        if l.direction > 1 {
            return Err(err(format!(
                "lighting.direction = {} is out of range (0 = forward, 1 = reverse)",
                l.direction
            )));
        }
        let n = l.breathing.colors.len();
        if !(1..=7).contains(&n) {
            return Err(err(format!(
                "lighting.breathing.colors has {n} entries (expected 1..=7)"
            )));
        }

        // Button actions (range-check DPI Lock / Fire Key parameters).
        for (i, action) in self.buttons.as_wire().iter().enumerate() {
            if let Err(e) = action.action_code() {
                return Err(err(format!(
                    "buttons.{} ({action}): {e}",
                    buttons_field_name(i)
                )));
            }
        }
        if !self.buttons.has_left_click() {
            return Err(err(
                "no button is assigned to Left Click; keep at least one button bound to left_click so the mouse stays usable".to_string(),
            ));
        }
        Ok(())
    }

    /// Loads `path`; a missing file yields the factory defaults, while an
    /// invalid file is reported as an error.
    pub fn load(path: &Path) -> Result<Option<Self>, In9Error> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let cfg = Self::from_toml(&text).map_err(|e| {
                    In9Error::Config(format!("{}: {e}", path.display()))
                })?;
                Ok(Some(cfg))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(In9Error::Config(format!(
                "cannot read {}: {e}",
                path.display()
            ))),
        }
    }

    /// Loads `path`, falling back to factory defaults when the file is missing
    /// or cannot be parsed. Keeps callers that must always open (e.g. scripts).
    #[allow(dead_code)] // part of the public config API; exercised by unit tests
    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).ok().flatten().unwrap_or_default()
    }

    /// Writes the configuration as pretty TOML, creating parent directories.
    pub fn save(&self, path: &Path) -> Result<(), In9Error> {
        self.validate()?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    In9Error::Config(format!(
                        "cannot create directory {}: {e}",
                        parent.display()
                    ))
                })?;
            }
        }
        std::fs::write(path, self.to_toml()).map_err(|e| {
            In9Error::Config(format!("cannot write {}: {e}", path.display()))
        })
    }

    /// Serializes to human-readable TOML with a short header comment.
    pub fn to_toml(&self) -> String {
        const HEADER: &str = "\
# Inphic IN9 configuration (local-first, plain TOML)
# DPI values depend on the optical sensor (PAW3325 default: 200..5000 step 100 then 5500..10000;
# PAW3395: 50..26000 step 50); active_dpi_stage is 0-based.
# lighting.brightness and lighting.speed are raw 0..=3 values (the GUI shows 1..=4).
# Button actions: left_click, right_click, dpi_loop, dpi+, dpi-, dpi_lock:800,
# three_click, fire_key:<interval 5..255>:<count 0..255>, media:<name>, disable, ...
";
        match toml::to_string_pretty(self) {
            Ok(body) => format!("{HEADER}\n{body}"),
            Err(e) => format!("{HEADER}\n# serialization error: {e}\n"),
        }
    }

    /// Parses and validates TOML text.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let cfg: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        cfg.validate().map_err(|e| e.to_string())?;
        Ok(cfg)
    }

    /// One-line human summary of the active settings.
    #[allow(dead_code)] // part of the public config API; exercised by unit tests
    pub fn summary(&self) -> String {
        format!(
            "{} polling, active DPI stage {} ({} DPI), lighting {} (brightness {}, speed {}), LOD {} mm, debounce {} ms, power-down {} min, motion wake-up {}",
            self.polling_rate,
            self.active_dpi_stage + 1,
            self.dpi_stages[self.active_dpi_stage as usize],
            self.lighting.mode.label(),
            self.lighting.brightness + 1,
            self.lighting.speed + 1,
            self.lod_mm,
            self.debounce_ms,
            self.powerdown_min,
            if self.motion_wakeup { "on" } else { "off" },
        )
    }
}

fn buttons_field_name(wire_id: usize) -> &'static str {
    match wire_id {
        0 => "left",
        1 => "right",
        2 => "middle",
        3 => "backward",
        4 => "forward",
        5 => "dpi",
        _ => "?",
    }
}

/// Default config path: `$XDG_CONFIG_HOME/inphic-in9/config.toml`, else
/// `$HOME/.config/inphic-in9/config.toml`, else `./inphic-in9/config.toml`.
pub fn default_config_path() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        let p = PathBuf::from(xdg);
        if !p.as_os_str().is_empty() {
            return p.join("inphic-in9").join("config.toml");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let p = PathBuf::from(home);
        if !p.as_os_str().is_empty() {
            return p.join(".config").join("inphic-in9").join("config.toml");
        }
    }
    PathBuf::from("inphic-in9").join("config.toml")
}

/// Abbreviates the home directory prefix as `~/...` for display.
pub fn display_path(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        if let Ok(rest) = path.strip_prefix(&home) {
            return format!("~/{}", rest.display());
        }
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{ChargingState, MediaAction, ShortcutAction};

    fn assert_defaults(c: &Config) {
        assert_eq!(c.polling_rate, PollingRate::Hz500);
        assert_eq!(c.active_dpi_stage, 2);
        assert_eq!(c.dpi_stages, [1000, 1600, 2400, 3200, 5000, 6000, 6000, 6000]);
        assert_eq!(c.dpi_enabled, [true, true, true, true, true, true, false, false]);
        assert_eq!(c.dpi_colors[0], Rgb::new(0xff, 0, 0));
        assert_eq!(c.dpi_colors[5], Rgb::new(0xff, 0, 0xff));
        assert_eq!(c.dpi_colors[7], Rgb::WHITE);
        assert_eq!(c.lighting.mode, LightingMode::ColorfulStreaming);
        assert_eq!((c.lighting.brightness, c.lighting.speed, c.lighting.direction), (1, 1, 0));
        assert_eq!(c.lod_mm, 2);
        assert_eq!(c.debounce_ms, 12);
        assert_eq!(c.powerdown_min, 6);
        assert!(!c.lights_off_on_move);
        assert!(c.motion_wakeup);
        assert_eq!(c.buttons.left, ButtonAction::LeftClick);
        assert_eq!(c.buttons.right, ButtonAction::RightClick);
        assert_eq!(c.buttons.middle, ButtonAction::MiddleClick);
        assert_eq!(c.buttons.backward, ButtonAction::Backward);
        assert_eq!(c.buttons.forward, ButtonAction::Forward);
        assert_eq!(c.buttons.dpi, ButtonAction::DpiLoop);
    }

    #[test]
    fn default_config_matches_factory_values() {
        let c = Config::default();
        assert_defaults(&c);
        c.validate().unwrap();
        c.validate_for_sensor(SensorKind::Paw3325).unwrap();
        c.validate_for_sensor(SensorKind::Paw3395).unwrap();
        assert_eq!(Config::reset_defaults(), c);
    }

    #[test]
    fn default_toml_is_human_readable() {
        let text = Config::default().to_toml();
        for needle in [
            "polling_rate = 500",
            "active_dpi_stage = 2",
            "dpi_stages = [\n    1000,\n    1600,",
            "lod_mm = 2",
            "debounce_ms = 12",
            "powerdown_min = 6",
            "motion_wakeup = true",
            "[lighting]",
            "mode = \"colorful_streaming\"",
            "brightness = 1",
            "speed = 1",
            "direction = 0",
            "[lighting.breathing]",
            "\"#3B82F6\"",
            "[lighting.steady]",
            "color = \"#3B82F6\"",
            "[lighting.flicker]",
            "[lighting.colorful_steady]",
            "[buttons]",
            "left = \"left_click\"",
            "right = \"right_click\"",
            "middle = \"middle_click\"",
            "backward = \"backward\"",
            "forward = \"forward\"",
            "dpi = \"dpi_loop\"",
        ] {
            assert!(text.contains(needle), "missing `{needle}` in:\n{text}");
        }
    }

    #[test]
    fn toml_round_trip_default() {
        let original = Config::default();
        let text = original.to_toml();
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(parsed, original);
        assert_eq!(Config::from_toml(&text).unwrap(), original);
        parsed.validate().unwrap();
    }

    #[test]
    fn toml_round_trip_custom_values() {
        let mut cfg = Config::default();
        cfg.polling_rate = PollingRate::Hz1000;
        cfg.active_dpi_stage = 4;
        cfg.dpi_stages = [200, 400, 800, 1600, 3200, 6400, 12_800, 26_000];
        cfg.dpi_enabled = [true, true, true, true, true, true, true, true];
        cfg.dpi_colors[0] = Rgb::new(0x12, 0x34, 0x56);
        cfg.lighting.mode = LightingMode::Breathing;
        cfg.lighting.brightness = 3;
        cfg.lighting.speed = 0;
        cfg.lighting.direction = 1;
        cfg.lighting.breathing.colors = vec![Rgb::new(1, 2, 3), Rgb::new(4, 5, 6)];
        cfg.lighting.steady.color = Rgb::new(0xaa, 0xbb, 0xcc);
        cfg.lighting.flicker.colors = [Rgb::new(9, 8, 7), Rgb::new(6, 5, 4)];
        cfg.lighting.colorful_steady.colors[6] = Rgb::new(0xfe, 0xdc, 0xba);
        cfg.lod_mm = 1;
        cfg.debounce_ms = 0;
        cfg.powerdown_min = 10;
        cfg.lights_off_on_move = true;
        cfg.motion_wakeup = false;
        cfg.buttons.left = ButtonAction::LeftClick;
        cfg.buttons.right = ButtonAction::LeftClick;
        cfg.buttons.middle = ButtonAction::DpiLock(800);
        cfg.buttons.backward = ButtonAction::FireKey { interval: 50, count: 3 };
        cfg.buttons.forward = ButtonAction::Media(MediaAction::PlayPause);
        cfg.buttons.dpi = ButtonAction::Shortcut(ShortcutAction::Copy);

        let text = cfg.to_toml();
        assert!(text.contains("\"#123456\""));
        assert!(text.contains("mode = \"breathing\""));
        assert!(text.contains("middle = \"dpi_lock:800\""));
        assert!(text.contains("backward = \"fire_key:50:3\""));
        assert!(text.contains("forward = \"media:play_pause\""));
        assert!(text.contains("dpi = \"shortcut:copy\""));
        assert!(text.contains("lod_mm = 1"));
        assert!(text.contains("motion_wakeup = false"));

        let parsed = Config::from_toml(&text).unwrap();
        assert_eq!(parsed, cfg);
        // PAW3395 values (up to 26000 DPI) validate and encode for that sensor.
        parsed.validate_for_sensor(SensorKind::Paw3395).unwrap();
        assert!(parsed.validate_for_sensor(SensorKind::Paw3325).is_err());
        protocol::preview_config_packets(&parsed, SensorKind::Paw3395).unwrap();
    }

    #[test]
    fn toml_round_trip_all_lighting_modes() {
        for mode in LightingMode::ALL {
            let mut cfg = Config::default();
            cfg.lighting.mode = mode;
            let text = cfg.to_toml();
            let parsed = Config::from_toml(&text).unwrap();
            assert_eq!(parsed.lighting.mode, mode);
            assert_eq!(parsed, cfg);
        }
    }

    #[test]
    fn toml_round_trip_all_button_actions() {
        let actions = [
            ButtonAction::LeftClick,
            ButtonAction::RightClick,
            ButtonAction::MiddleClick,
            ButtonAction::Backward,
            ButtonAction::Forward,
            ButtonAction::DpiLoop,
            ButtonAction::DpiPlus,
            ButtonAction::DpiMinus,
            ButtonAction::DpiLock(1200),
            ButtonAction::ThreeClick,
            ButtonAction::FireKey { interval: 255, count: 0 },
            ButtonAction::SwitchEffect,
            ButtonAction::Media(MediaAction::VolumeDown),
            ButtonAction::Shortcut(ShortcutAction::Maximize),
            ButtonAction::Disable,
        ];
        for action in actions {
            let mut cfg = Config::default();
            cfg.buttons.forward = action;
            let text = cfg.to_toml();
            let parsed = Config::from_toml(&text).unwrap();
            assert_eq!(parsed.buttons.forward, action, "{text}");
            assert_eq!(parsed, cfg);
        }
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "inphic-in9-config-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("nested").join("config.toml");

        // Missing file -> None / defaults.
        assert_eq!(Config::load(&path).unwrap(), None);
        assert_eq!(Config::load_or_default(&path), Config::default());

        let mut cfg = Config::default();
        cfg.polling_rate = PollingRate::Hz250;
        cfg.lighting.mode = LightingMode::Wave;
        cfg.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), Some(cfg.clone()));
        assert_eq!(Config::load_or_default(&path), cfg);

        // Corrupt file -> error on load, defaults on load_or_default.
        std::fs::write(&path, "polling_rate = 333\n").unwrap();
        assert!(Config::load(&path).is_err());
        assert_eq!(Config::load_or_default(&path), Config::default());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let cfg = Config::from_toml("polling_rate = 1000\n").unwrap();
        let mut expected = Config::default();
        expected.polling_rate = PollingRate::Hz1000;
        assert_eq!(cfg, expected);
    }

    #[test]
    fn validation_rejects_bad_values() {
        let mut c = Config::default();
        c.active_dpi_stage = 8;
        assert!(c.validate().is_err());

        let mut c = Config::default();
        c.active_dpi_stage = 6; // disabled stage
        assert!(c.validate().is_err());

        let mut c = Config::default();
        c.dpi_enabled = [false; DPI_STAGE_COUNT];
        assert!(c.validate().is_err());

        let mut c = Config::default();
        c.dpi_stages[3] = 1234;
        assert!(c.validate().is_err());

        // Sensor-specific validation: PAW3325 accepts its 59-entry table and
        // rejects PAW3395-only values such as 50 or 1050 DPI.
        let mut c = Config::default();
        c.dpi_stages = [200, 1000, 2400, 5000, 5500, 6400, 8000, 10_000];
        c.validate().unwrap();
        c.validate_for_sensor(SensorKind::Paw3325).unwrap();
        c.validate_for_sensor(SensorKind::Paw3395).unwrap();
        c.dpi_stages[0] = 50;
        assert!(c.validate().is_ok()); // 50 is valid for PAW3395
        assert!(c.validate_for_sensor(SensorKind::Paw3395).is_ok());
        assert!(c.validate_for_sensor(SensorKind::Paw3325).is_err());
        c.dpi_stages[0] = 1050;
        assert!(c.validate_for_sensor(SensorKind::Paw3395).is_ok());
        assert!(c.validate_for_sensor(SensorKind::Paw3325).is_err());
        c.dpi_stages[0] = 5325;
        assert!(c.validate().is_err());
        assert!(c.validate_for_sensor(SensorKind::Paw3395).is_err());
        assert!(c.validate_for_sensor(SensorKind::Paw3325).is_err());

        let mut c = Config::default();
        c.lod_mm = 3;
        assert!(c.validate().is_err());

        let mut c = Config::default();
        c.debounce_ms = 31;
        assert!(c.validate().is_err());

        let mut c = Config::default();
        c.powerdown_min = 2;
        assert!(c.validate().is_err());
        c.powerdown_min = 11;
        assert!(c.validate().is_err());

        let mut c = Config::default();
        c.lighting.brightness = 4;
        assert!(c.validate().is_err());

        let mut c = Config::default();
        c.lighting.speed = 4;
        assert!(c.validate().is_err());

        let mut c = Config::default();
        c.lighting.direction = 2;
        assert!(c.validate().is_err());

        let mut c = Config::default();
        c.lighting.breathing.colors.clear();
        assert!(c.validate().is_err());
        c.lighting.breathing.colors = vec![Rgb::WHITE; 8];
        assert!(c.validate().is_err());

        let mut c = Config::default();
        c.buttons.backward = ButtonAction::DpiLock(250);
        assert!(c.validate().is_err());

        let mut c = Config::default();
        c.buttons.dpi = ButtonAction::FireKey { interval: 4, count: 1 };
        assert!(c.validate().is_err());
    }

    #[test]
    fn left_click_safeguard() {
        let mut c = Config::default();
        assert!(c.buttons.has_left_click());
        c.buttons.left = ButtonAction::DpiLoop;
        // The primary button is no longer Left Click, so the safeguard trips.
        assert!(!c.buttons.has_left_click());
        assert!(c.validate().is_err());
        // Moving Left Click to another physical button satisfies the safeguard.
        c.buttons.right = ButtonAction::LeftClick;
        c.validate().unwrap();
        for i in 0..BUTTON_COUNT as u8 {
            c.buttons.set(i, ButtonAction::Disable);
        }
        assert!(!c.buttons.has_left_click());
        let err = c.validate().unwrap_err().to_string();
        assert!(err.contains("Left Click"), "{err}");
        // Refuses to serialize-save an invalid config.
        let path = std::env::temp_dir().join(format!(
            "inphic-in9-leftclick-test-{}.toml",
            std::process::id()
        ));
        assert!(c.save(&path).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn buttons_wire_mapping() {
        let mut b = ButtonsConfig::default();
        assert_eq!(b.get(3), Some(ButtonAction::Backward));
        assert_eq!(b.get(4), Some(ButtonAction::Forward));
        assert_eq!(b.get(5), Some(ButtonAction::DpiLoop));
        assert_eq!(b.get(6), None);
        assert!(b.set(3, ButtonAction::DpiPlus));
        assert!(!b.set(9, ButtonAction::DpiPlus));
        let wire = b.as_wire();
        assert_eq!(wire[3], ButtonAction::DpiPlus);
        assert_eq!(ButtonsConfig::from_wire(wire), b);
    }

    #[test]
    fn charging_state_labels() {
        assert_eq!(ChargingState::from_byte(0), ChargingState::Normal);
        assert_eq!(ChargingState::from_byte(1), ChargingState::Charging);
        assert_eq!(ChargingState::from_byte(2), ChargingState::Complete);
        assert_eq!(ChargingState::from_byte(9), ChargingState::Other(9));
        assert!(ChargingState::Charging.is_charging());
        assert!(ChargingState::Complete.is_charging());
        assert!(!ChargingState::Normal.is_charging());
    }

    #[test]
    fn summary_is_stable() {
        let s = Config::default().summary();
        assert!(s.contains("500 Hz polling"));
        assert!(s.contains("stage 3 (2400 DPI)"));
        assert!(s.contains("Colorful Streaming"));
    }
}
