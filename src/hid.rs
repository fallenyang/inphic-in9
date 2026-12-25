//! Pure Linux hidraw transport for the Inphic IN9 (no C HID libraries).
//!
//! Devices are discovered dynamically by scanning `/sys/class/hidraw/hidraw*`
//! and matching:
//! - `device/uevent` -> `HID_ID=0003:0000248A:00005B2E` (wired) or
//!   `HID_ID=0003:0000248A:00005B2F` (2.4 GHz wireless dongle), and
//! - `device/report_descriptor` -> Vendor Usage Page `0xFF00` (`06 00 ff`) and
//!   Report ID `0x0C` (`85 0c`).
//!
//! When both wired and wireless devices are present, wired (`5b2e`) wins,
//! mirroring the vendor tool's handle priority (`[this+0x204]` first).

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::config::Config;
use crate::protocol::{
    build_battery_query, build_config_packets, build_handshake, parse_battery_reply, BatteryInfo,
    SensorKind, Seq, PACKET_LEN, REPORT_ID,
};

pub const VID: u16 = 0x248a;
pub const PID_WIRED: u16 = 0x5b2e;
pub const PID_WIRELESS: u16 = 0x5b2f;

/// Delay after each `HIDIOCSFEATURE` write (exe: `Sleep(60)`).
pub const WRITE_SETTLE: Duration = Duration::from_millis(60);
/// Delay between the battery query write and the feature read (exe: `Sleep(10)`).
pub const BATTERY_READ_DELAY: Duration = Duration::from_millis(10);

const SYSFS_HIDRAW: &str = "/sys/class/hidraw";

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub enum In9Error {
    #[error(
        "no Inphic IN9 device found (expected a hidraw node for 248a:5b2e wired or 248a:5b2f 2.4GHz wireless)"
    )]
    DeviceNotFound,

    #[error(
        "permission denied opening {path} (install the udev rule with: sudo ./install-udev.sh)"
    )]
    PermissionDenied { path: String },

    #[error("HID transport error on {path}: {message}")]
    Transport { path: String, message: String },

    #[error("protocol error: {0}")]
    Protocol(String),

    #[error("config error: {0}")]
    Config(String),
}

impl In9Error {
    #[allow(dead_code)] // convenience accessor, exercised by unit tests
    pub fn permission_path(&self) -> Option<&str> {
        match self {
            In9Error::PermissionDenied { path } => Some(path),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Linux hidraw ioctls
// ---------------------------------------------------------------------------

/// `_IOC(dir, type, nr, size)` from `<asm-generic/ioctl.h>`.
///
/// Linux hidraw defines both feature ioctls as read|write (`dir = 3`) with the
/// buffer size encoded in the request number.
/// - `HIDIOCSFEATURE(33)` = `_IOC(3, 'H', 0x06, 33)` = `0xC0214806`
/// - `HIDIOCGFEATURE(33)` = `_IOC(3, 'H', 0x07, 33)` = `0xC0214807`
const fn ioc(dir: u64, ty: u8, nr: u8, size: usize) -> u64 {
    (dir << 30) | ((size as u64) << 16) | ((ty as u64) << 8) | (nr as u64)
}

const IOC_READ: u64 = 2;
const IOC_WRITE: u64 = 1;

pub const HIDIOCSFEATURE_33: libc::Ioctl =
    ioc(IOC_READ | IOC_WRITE, b'H', 0x06, PACKET_LEN) as libc::Ioctl;
pub const HIDIOCGFEATURE_33: libc::Ioctl =
    ioc(IOC_READ | IOC_WRITE, b'H', 0x07, PACKET_LEN) as libc::Ioctl;

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionMode {
    Wired,
    Wireless,
}

impl ConnectionMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Wired => "USB Wired",
            Self::Wireless => "2.4GHz Wireless",
        }
    }

    pub fn usb_id(self) -> &'static str {
        match self {
            Self::Wired => "248a:5b2e",
            Self::Wireless => "248a:5b2f",
        }
    }

    fn from_pid(pid: u16) -> Option<Self> {
        match pid {
            PID_WIRED => Some(Self::Wired),
            PID_WIRELESS => Some(Self::Wireless),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidrawCandidate {
    /// Kernel hidraw name, e.g. `hidraw3`.
    pub name: String,
    /// `/dev/hidraw3`.
    pub dev_path: PathBuf,
    /// `/sys/class/hidraw/hidraw3`.
    pub sys_path: PathBuf,
    pub mode: ConnectionMode,
}

/// Parses `HID_ID=0003:0000248A:00005B2E` out of a sysfs `uevent` file.
/// Returns `(bus, vendor, product)`.
fn parse_hid_id(uevent: &str) -> Option<(u16, u16, u16)> {
    for line in uevent.lines() {
        if let Some(rest) = line.trim().strip_prefix("HID_ID=") {
            let mut parts = rest.trim().split(':');
            let bus = parts.next()?;
            let vid = parts.next()?;
            let pid = parts.next()?;
            if parts.next().is_some() {
                return None;
            }
            let bus = u32::from_str_radix(bus, 16).ok()?;
            let vid = u32::from_str_radix(vid, 16).ok()?;
            let pid = u32::from_str_radix(pid, 16).ok()?;
            if bus > 0xffff || vid > 0xffff || pid > 0xffff {
                return None;
            }
            return Some((bus as u16, vid as u16, pid as u16));
        }
    }
    None
}

/// Checks that a HID report descriptor contains the vendor usage page
/// `0xFF00` (short item `06 00 ff`) and Report ID `0x0C` (`85 0c`).
fn descriptor_is_in9(desc: &[u8]) -> bool {
    let has_vendor_page = desc.windows(3).any(|w| w == [0x06, 0x00, 0xff]);
    let has_report_id = desc.windows(2).any(|w| w == [0x85, 0x0c]);
    has_vendor_page && has_report_id
}

fn hidraw_index(name: &str) -> u32 {
    name.strip_prefix("hidraw")
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(u32::MAX)
}

/// Sorts candidates so wired is preferred; ties broken by hidraw number.
fn sort_candidates(candidates: &mut [HidrawCandidate]) {
    candidates.sort_by_key(|c| (c.mode != ConnectionMode::Wired, hidraw_index(&c.name)));
}

fn scan_hidraw_dir(sys_root: &Path) -> Vec<HidrawCandidate> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(sys_root) else {
        return found;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("hidraw") {
            continue;
        }
        let sys_path = entry.path();
        let dev_dir = sys_path.join("device");

        let Ok(uevent) = fs::read_to_string(dev_dir.join("uevent")) else {
            continue;
        };
        let Some((bus, vid, pid)) = parse_hid_id(&uevent) else {
            continue;
        };
        if bus != 0x0003 || vid != VID {
            continue;
        }
        let Some(mode) = ConnectionMode::from_pid(pid) else {
            continue;
        };

        let Ok(desc) = fs::read(dev_dir.join("report_descriptor")) else {
            continue;
        };
        if !descriptor_is_in9(&desc) {
            continue;
        }

        found.push(HidrawCandidate {
            dev_path: PathBuf::from("/dev").join(&name),
            name,
            sys_path,
            mode,
        });
    }
    sort_candidates(&mut found);
    found
}

/// Scans `/sys/class/hidraw` for IN9 hidraw nodes, wired first.
pub fn find_candidates() -> Vec<HidrawCandidate> {
    scan_hidraw_dir(Path::new(SYSFS_HIDRAW))
}

// ---------------------------------------------------------------------------
// Device handle
// ---------------------------------------------------------------------------

pub struct In9Device {
    file: File,
    path: PathBuf,
    mode: ConnectionMode,
    seq: Seq,
}

impl In9Device {
    /// Discovers and opens the IN9 hidraw node read/write.
    ///
    /// Returns [`In9Error::DeviceNotFound`] when no matching node exists and
    /// [`In9Error::PermissionDenied`] when the node exists but cannot be opened
    /// (`EACCES` / `EPERM`), so the GUI can show the exact `install-udev.sh` hint.
    pub fn open() -> Result<Self, In9Error> {
        let candidates = find_candidates();
        if candidates.is_empty() {
            return Err(In9Error::DeviceNotFound);
        }

        let mut last_error: Option<In9Error> = None;
        for cand in candidates {
            let path_str = cand.dev_path.display().to_string();
            match OpenOptions::new().read(true).write(true).open(&cand.dev_path) {
                Ok(file) => {
                    return Ok(Self {
                        file,
                        path: cand.dev_path,
                        mode: cand.mode,
                        seq: Seq::default(),
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) if e.raw_os_error() == Some(libc::EACCES) || e.raw_os_error() == Some(libc::EPERM) => {
                    return Err(In9Error::PermissionDenied { path: path_str });
                }
                Err(e) => {
                    last_error = Some(In9Error::Transport {
                        path: path_str,
                        message: e.to_string(),
                    });
                }
            }
        }
        Err(last_error.unwrap_or(In9Error::DeviceNotFound))
    }

    pub fn path_display(&self) -> String {
        self.path.display().to_string()
    }

    pub fn mode(&self) -> ConnectionMode {
        self.mode
    }

    fn transport_error(&self, action: &str, e: io::Error) -> In9Error {
        In9Error::Transport {
            path: self.path_display(),
            message: format!("{action}: {e}"),
        }
    }

    fn set_feature_raw(&mut self, pkt: &[u8; PACKET_LEN]) -> Result<(), In9Error> {
        let mut buf = *pkt;
        let rc = unsafe {
            libc::ioctl(
                self.file.as_raw_fd(),
                HIDIOCSFEATURE_33,
                buf.as_mut_ptr() as *mut libc::c_void,
            )
        };
        if rc < 0 {
            return Err(self.transport_error("HIDIOCSFEATURE failed", io::Error::last_os_error()));
        }
        Ok(())
    }

    /// Sends one 33-byte feature report and waits 60 ms for the firmware to
    /// consume it (the vendor tool sleeps 60 ms after every configuration write).
    pub fn send_packet(&mut self, pkt: &[u8; PACKET_LEN]) -> Result<(), In9Error> {
        self.set_feature_raw(pkt)?;
        thread::sleep(WRITE_SETTLE);
        Ok(())
    }

    /// Reads the current 33-byte feature report (Report ID `0x0c`).
    pub fn get_feature_report(&mut self) -> Result<[u8; PACKET_LEN], In9Error> {
        let mut buf = [0u8; PACKET_LEN];
        buf[0] = REPORT_ID; // input: report number requested from hidraw
        let rc = unsafe {
            libc::ioctl(
                self.file.as_raw_fd(),
                HIDIOCGFEATURE_33,
                buf.as_mut_ptr() as *mut libc::c_void,
            )
        };
        if rc < 0 {
            return Err(self.transport_error("HIDIOCGFEATURE failed", io::Error::last_os_error()));
        }
        Ok(buf)
    }

    /// Sends handshake `0x0F` (`0c 01 0f 00 seq 01 01 ff`).
    pub fn handshake(&mut self) -> Result<(), In9Error> {
        let pkt = build_handshake(self.seq.next());
        self.send_packet(&pkt)
    }

    /// Sends the `0x20` battery/status query, waits 10 ms and reads back the
    /// feature report. Retries once if `reply[6] == 0` (mirroring the exe).
    pub fn query_battery(&mut self) -> Result<BatteryInfo, In9Error> {
        for attempt in 0..2 {
            let pkt = build_battery_query(self.seq.next());
            self.set_feature_raw(&pkt)?;
            thread::sleep(BATTERY_READ_DELAY);
            let reply = self.get_feature_report()?;
            if reply[6] == 0 && attempt == 0 {
                continue;
            }
            if reply[6] == 0 {
                return Err(In9Error::Protocol(
                    "device returned an empty battery/status reply (reply[6] == 0)".to_string(),
                ));
            }
            return parse_battery_reply(&reply).map_err(In9Error::Protocol);
        }
        Err(In9Error::Protocol(
            "battery query failed after two attempts".to_string(),
        ))
    }

    /// Queries `cmd 0x20` and maps `reply[15]` to the live [`SensorKind`].
    pub fn detect_sensor(&mut self) -> Result<SensorKind, In9Error> {
        let info = self.query_battery()?;
        Ok(SensorKind::from_id(info.sensor_id))
    }

    /// Sends every packet for `config` in order, cycling the sequence byte
    /// through `1..=255`, encoded for the live sensor (`query_battery()` byte
    /// 15) unless `sensor_override` is supplied. Returns the number of packets
    /// written.
    pub fn apply_config(
        &mut self,
        config: &Config,
        sensor_override: Option<SensorKind>,
    ) -> Result<usize, In9Error> {
        let sensor = match sensor_override {
            Some(sensor) => sensor,
            None => self.detect_sensor()?,
        };
        self.apply_config_with_sensor(config, sensor)
    }

    /// Applies `config` encoded for an explicit sensor kind.
    pub fn apply_config_with_sensor(
        &mut self,
        config: &Config,
        sensor: SensorKind,
    ) -> Result<usize, In9Error> {
        config.validate_for_sensor(sensor)?;
        let packets = build_config_packets(config, &mut self.seq, sensor)
            .map_err(In9Error::Config)?;
        for pkt in &packets {
            self.send_packet(pkt)?;
        }
        Ok(packets.len())
    }

    /// Sends an explicit list of packets with the device's sequence counter
    /// (used by CLI setters that only touch a single setting).
    pub fn send_all(&mut self, packets: &[[u8; PACKET_LEN]]) -> Result<usize, In9Error> {
        for pkt in packets {
            self.send_packet(pkt)?;
        }
        Ok(packets.len())
    }

    /// Builds packets with the device's sequence counter (so they continue
    /// after the handshake byte) and sends them all in order.
    pub fn apply_with<F>(&mut self, build: F) -> Result<usize, In9Error>
    where
        F: FnOnce(&mut Seq) -> Result<Vec<[u8; PACKET_LEN]>, String>,
    {
        let packets = build(&mut self.seq).map_err(In9Error::Config)?;
        self.send_all(&packets)
    }

}

/// Probes the device: opens it, performs the handshake and reads battery,
/// sensor and charging state. Runs on a background thread from the GUI.
pub fn probe_device() -> Result<(ConnectionMode, String, BatteryInfo), In9Error> {
    let mut dev = In9Device::open()?;
    let path = dev.path_display();
    let mode = dev.mode();
    dev.handshake()?;
    let battery = dev.query_battery()?;
    Ok((mode, path, battery))
}

// ---------------------------------------------------------------------------
// Tests (pure logic only; no hidraw or USB device is ever opened)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_numbers_match_linux_hidraw() {
        assert_eq!(HIDIOCSFEATURE_33 as u64, 0xC021_4806);
        assert_eq!(HIDIOCGFEATURE_33 as u64, 0xC021_4807);
    }

    #[test]
    fn parse_hid_id_recognises_in9_ids() {
        let wired = "DRIVER=hid-generic\nHID_ID=0003:0000248A:00005B2E\nHID_NAME=Inphic IN9\n";
        assert_eq!(parse_hid_id(wired), Some((0x0003, 0x248a, 0x5b2e)));
        let wireless = "HID_ID=0003:0000248A:00005B2F\n";
        assert_eq!(parse_hid_id(wireless), Some((0x0003, 0x248a, 0x5b2f)));
        // Lowercase hex is accepted too.
        assert_eq!(
            parse_hid_id("HID_ID=0003:0000248a:00005b2e"),
            Some((0x0003, 0x248a, 0x5b2e))
        );
        assert_eq!(parse_hid_id("HID_NAME=nope\n"), None);
        assert_eq!(parse_hid_id("HID_ID=0003:0000248A\n"), None);
        assert_eq!(parse_hid_id("HID_ID=zz:zz:zz\n"), None);
        assert_eq!(parse_hid_id("HID_ID=0003:0000248A:00005B2E:extra\n"), None);
    }

    #[test]
    fn connection_mode_pid_mapping() {
        assert_eq!(ConnectionMode::from_pid(0x5b2e), Some(ConnectionMode::Wired));
        assert_eq!(ConnectionMode::from_pid(0x5b2f), Some(ConnectionMode::Wireless));
        assert_eq!(ConnectionMode::from_pid(0x5b30), None);
        assert_eq!(ConnectionMode::Wired.usb_id(), "248a:5b2e");
        assert_eq!(ConnectionMode::Wireless.usb_id(), "248a:5b2f");
        assert_eq!(ConnectionMode::Wired.label(), "USB Wired");
        assert_eq!(ConnectionMode::Wireless.label(), "2.4GHz Wireless");
    }

    #[test]
    fn descriptor_requires_vendor_page_and_report_id() {
        let good = [0x05, 0x01, 0x09, 0x02, 0xa1, 0x01, 0x85, 0x0c, 0x06, 0x00, 0xff, 0x09, 0x01];
        assert!(descriptor_is_in9(&good));
        // Missing vendor usage page 0xFF00.
        let no_page = [0x05, 0x01, 0x09, 0x02, 0x85, 0x0c, 0x09, 0x01];
        assert!(!descriptor_is_in9(&no_page));
        // Missing report ID 0x0C (has 0x05 instead).
        let wrong_id = [0x06, 0x00, 0xff, 0x85, 0x05, 0x09, 0x01];
        assert!(!descriptor_is_in9(&wrong_id));
        // Empty / garbage descriptors.
        assert!(!descriptor_is_in9(&[]));
        assert!(!descriptor_is_in9(&[0x00; 64]));
        // Bytes may appear in any order.
        let reversed = [0x85, 0x0c, 0xaa, 0xbb, 0x06, 0x00, 0xff];
        assert!(descriptor_is_in9(&reversed));
    }

    #[test]
    fn candidates_prefer_wired_then_hidraw_number() {
        let cand = |name: &str, mode: ConnectionMode| HidrawCandidate {
            name: name.to_string(),
            dev_path: PathBuf::from("/dev").join(name),
            sys_path: PathBuf::from("/sys/class/hidraw").join(name),
            mode,
        };
        let mut list = vec![
            cand("hidraw10", ConnectionMode::Wireless),
            cand("hidraw3", ConnectionMode::Wireless),
            cand("hidraw7", ConnectionMode::Wired),
            cand("hidraw2", ConnectionMode::Wired),
            cand("hidraw11", ConnectionMode::Wireless),
        ];
        sort_candidates(&mut list);
        let names: Vec<&str> = list.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["hidraw2", "hidraw7", "hidraw3", "hidraw10", "hidraw11"]);
        assert_eq!(list[0].mode, ConnectionMode::Wired);
    }

    #[test]
    fn scan_missing_sysfs_is_empty_not_panic() {
        assert!(scan_hidraw_dir(Path::new("/nonexistent/inphic-in9/sysfs")).is_empty());
    }

    #[test]
    fn scan_ignores_unrelated_or_incomplete_entries() {
        // Build a tiny fake sysfs tree in the temp dir to exercise the scanner
        // without touching any real device.
        let root = std::env::temp_dir().join(format!(
            "inphic-in9-fake-sysfs-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let mk = |name: &str, uevent: &str, desc: &[u8]| {
            let dev = root.join(name).join("device");
            fs::create_dir_all(&dev).unwrap();
            fs::write(dev.join("uevent"), uevent).unwrap();
            fs::write(dev.join("report_descriptor"), desc).unwrap();
        };
        let good_desc: &[u8] = &[0x06, 0x00, 0xff, 0x85, 0x0c, 0x09, 0x01];
        mk("hidraw10", "HID_ID=0003:0000248A:00005B2F\n", good_desc); // wireless
        mk("hidraw4", "HID_ID=0003:0000248A:00005B2E\n", good_desc); // wired
        mk("hidraw5", "HID_ID=0003:0000248A:00005B2E\n", &[0x06, 0x00, 0xff]); // no report id
        mk("hidraw6", "HID_ID=0003:00001234:00005B2E\n", good_desc); // wrong vendor
        mk("hidraw7", "HID_ID=0003:0000248A:00008367\n", good_desc); // unrelated 8367
        mk("hidraw8", "HID_ID=0003:0000248A:00005B2E\n", &[0x85, 0x0c]); // no vendor page
        // Entry without uevent/descriptor files is skipped.
        fs::create_dir_all(root.join("hidraw9/device")).unwrap();
        fs::write(root.join("not-hidraw"), "x").unwrap();

        let found = scan_hidraw_dir(&root);
        let names: Vec<&str> = found.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["hidraw4", "hidraw10"]);
        assert_eq!(found[0].mode, ConnectionMode::Wired);
        assert_eq!(found[1].mode, ConnectionMode::Wireless);
        assert_eq!(found[0].dev_path, PathBuf::from("/dev/hidraw4"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn error_messages_are_actionable() {
        let e = In9Error::PermissionDenied { path: "/dev/hidraw0".into() };
        assert!(e.to_string().contains("sudo ./install-udev.sh"));
        assert_eq!(e.permission_path(), Some("/dev/hidraw0"));
        let e = In9Error::DeviceNotFound;
        assert!(e.to_string().contains("248a:5b2e"));
        assert!(e.to_string().contains("248a:5b2f"));
        assert_eq!(e.permission_path(), None);
    }
}
