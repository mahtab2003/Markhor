// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-disks core — pure parsing + safety guards.
//!
//! Everything destructive is decided here, away from the
//! UI, so the guards are unit-testable: the system disk
//! (whatever holds /, /boot, /boot/efi or swap) can never
//! be erased, erase needs the device name typed back, and
//! a mounted volume must be unmounted first.

use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub kind: String, // disk | part | loop | rom | lvm | crypt …
    pub fstype: Option<String>,
    pub label: Option<String>,
    pub mountpoints: Vec<String>,
    pub removable: bool,
    pub readonly: bool,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub uuid: Option<String>,
    pub fsused: Option<u64>,
    pub fsuse_pct: Option<f64>,
    pub children: Vec<Device>,
}

impl Device {
    pub fn display_name(&self) -> String {
        if let Some(l) = &self.label {
            if !l.trim().is_empty() {
                return l.clone();
            }
        }
        if self.kind == "disk" {
            if let Some(m) = &self.model {
                if !m.trim().is_empty() {
                    return m.trim().to_string();
                }
            }
        }
        self.name.clone()
    }
    /// Real mount (lsblk reports "[SWAP]" as a mountpoint).
    pub fn mountpoint(&self) -> Option<&str> {
        self.mountpoints
            .iter()
            .map(|s| s.as_str())
            .find(|m| !m.is_empty() && *m != "[SWAP]")
    }
    pub fn is_swap(&self) -> bool {
        self.mountpoints.iter().any(|m| m == "[SWAP]")
            || self.fstype.as_deref() == Some("swap")
    }
    pub fn mounted_subtree(&self) -> bool {
        self.mountpoint().is_some()
            || self.is_swap()
            || self.children.iter().any(|c| c.mounted_subtree())
    }
    pub fn used_frac(&self) -> Option<f64> {
        if let Some(p) = self.fsuse_pct {
            return Some((p / 100.0).clamp(0.0, 1.0));
        }
        match self.fsused {
            Some(u) if self.size > 0 => Some((u as f64 / self.size as f64).clamp(0.0, 1.0)),
            _ => None,
        }
    }
    pub fn subtree_contains(&self, path: &str) -> bool {
        self.path == path || self.children.iter().any(|c| c.subtree_contains(path))
    }
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(|x| x.as_str())
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
}
fn u(v: &Value, k: &str) -> Option<u64> {
    v.get(k).and_then(|x| {
        x.as_u64()
            .or_else(|| x.as_str().and_then(|t| t.parse().ok()))
    })
}
fn b(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::Bool(x)) => *x,
        Some(Value::String(x)) => x == "1" || x.eq_ignore_ascii_case("true"),
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        _ => false,
    }
}

fn parse_dev(v: &Value) -> Option<Device> {
    let name = s(v, "name")?;
    let path = s(v, "path").unwrap_or_else(|| format!("/dev/{}", name));
    let mountpoints = match v.get("mountpoints") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(|t| t.to_string()))
            .collect(),
        _ => s(v, "mountpoint").into_iter().collect(),
    };
    let children = match v.get("children") {
        Some(Value::Array(a)) => a.iter().filter_map(parse_dev).collect(),
        _ => Vec::new(),
    };
    Some(Device {
        name,
        path,
        size: u(v, "size").unwrap_or(0),
        kind: s(v, "type").unwrap_or_else(|| "disk".into()),
        fstype: s(v, "fstype"),
        label: s(v, "label"),
        mountpoints,
        removable: b(v, "rm"),
        readonly: b(v, "ro"),
        model: s(v, "model"),
        serial: s(v, "serial"),
        uuid: s(v, "uuid"),
        fsused: u(v, "fsused"),
        fsuse_pct: v
            .get("fsuse%")
            .and_then(|x| x.as_f64().or_else(|| x.as_str()?.trim_end_matches('%').parse().ok())),
        children,
    })
}

/// Parse `lsblk -J -b -o NAME,PATH,SIZE,TYPE,FSTYPE,LABEL,
/// MOUNTPOINTS,RM,RO,MODEL,SERIAL,UUID,FSUSED,FSUSE%`.
pub fn parse_lsblk(json: &str) -> Result<Vec<Device>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("lsblk output: {}", e))?;
    let arr = v
        .get("blockdevices")
        .and_then(|x| x.as_array())
        .ok_or("lsblk output has no blockdevices")?;
    Ok(arr.iter().filter_map(parse_dev).collect())
}

/// Depth-first (device, depth, parent path) for the sidebar.
pub fn flatten<'a>(devices: &'a [Device]) -> Vec<(&'a Device, usize, Option<&'a str>)> {
    fn walk<'a>(
        d: &'a Device,
        depth: usize,
        parent: Option<&'a str>,
        out: &mut Vec<(&'a Device, usize, Option<&'a str>)>,
    ) {
        out.push((d, depth, parent));
        for c in &d.children {
            walk(c, depth + 1, Some(&d.path), out);
        }
    }
    let mut out = Vec::new();
    for d in devices {
        walk(d, 0, None, &mut out);
    }
    out
}

pub fn find<'a>(devices: &'a [Device], path: &str) -> Option<&'a Device> {
    for d in devices {
        if d.path == path {
            return Some(d);
        }
        if let Some(f) = find(&d.children, path) {
            return Some(f);
        }
    }
    None
}

/// Device sources backing /, /boot, /boot/efi (from
/// /proc/mounts text) plus swap devices (/proc/swaps text).
pub fn system_sources(mounts: &str, swaps: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in mounts.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 2
            && matches!(f[1], "/" | "/boot" | "/boot/efi" | "/efi")
            && f[0].starts_with("/dev/")
            && !out.iter().any(|x| x == f[0])
        {
            out.push(f[0].to_string());
        }
    }
    for line in swaps.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if !f.is_empty() && f[0].starts_with("/dev/") && !out.iter().any(|x| x == f[0]) {
            out.push(f[0].to_string());
        }
    }
    out
}

/// True when `path` is, contains, or sits on the same
/// physical disk as a system source. Erasing any part of
/// the disk the running system lives on is refused, even
/// a sibling data partition — one wrong click there is
/// unrecoverable, and Disk Utility parity is not worth it.
pub fn is_system_device(path: &str, devices: &[Device], sources: &[String]) -> bool {
    for src in sources {
        if src == path {
            return true;
        }
        for top in devices {
            if top.subtree_contains(src) && top.subtree_contains(path) {
                return true;
            }
        }
        if src.starts_with(path) || path.starts_with(src.as_str()) {
            return true;
        }
    }
    false
}

/// A plain /dev/<name> with no further path components —
/// the only shape ever handed to mkfs/pkexec.
pub fn valid_device_path(p: &str) -> bool {
    let Some(rest) = p.strip_prefix("/dev/") else {
        return false;
    };
    !rest.is_empty()
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The erase gate. `typed` must be the device name exactly
/// (e.g. "sdb1"), the volume must be unmounted, writable,
/// a disk/partition, and not part of the system disk.
pub fn erase_guard(
    dev: &Device,
    devices: &[Device],
    sources: &[String],
    typed: &str,
) -> Result<(), String> {
    if !valid_device_path(&dev.path) {
        return Err(format!("{} is not a plain device path", dev.path));
    }
    if is_system_device(&dev.path, devices, sources) {
        return Err(format!(
            "{} is part of the disk this system runs from — erase is refused",
            dev.name
        ));
    }
    if dev.readonly {
        return Err(format!("{} is read-only", dev.name));
    }
    if !matches!(dev.kind.as_str(), "disk" | "part") {
        return Err(format!("{} is a {} device — erase is not supported", dev.name, dev.kind));
    }
    if dev.mounted_subtree() {
        return Err(format!(
            "{} (or a partition on it) is mounted — unmount it first",
            dev.name
        ));
    }
    if typed.trim() != dev.name {
        return Err(format!("Type {} to confirm the erase", dev.name));
    }
    Ok(())
}

pub const FORMATS: &[(&str, &str)] = &[
    ("ext4", "Ext4 (Linux)"),
    ("exfat", "exFAT (cross-platform)"),
    ("fat32", "FAT32 (MS-DOS)"),
    ("ntfs", "NTFS (Windows)"),
    ("btrfs", "Btrfs (Linux)"),
    ("xfs", "XFS (Linux)"),
];

/// Volume label rules per filesystem (conservative subset).
pub fn validate_label(fstype: &str, label: &str) -> Result<String, String> {
    let label = label.trim();
    if label.is_empty() {
        return Err("Give the volume a name".into());
    }
    let max = match fstype {
        "fat32" => 11,
        "exfat" => 15,
        "xfs" => 12,
        "ext4" => 16,
        _ => 32,
    };
    if label.chars().count() > max {
        return Err(format!("Name is too long for {} ({} characters max)", fstype, max));
    }
    let ok = label
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'));
    if !ok {
        return Err("Name may use letters, numbers, spaces, - _ . only".into());
    }
    Ok(label.to_string())
}

/// mkfs argv for a format, or None for an unknown format.
pub fn mkfs_args(fstype: &str, label: &str, path: &str) -> Option<Vec<String>> {
    let v: Vec<&str> = match fstype {
        "ext4" => vec!["mkfs.ext4", "-F", "-L", label, path],
        "exfat" => vec!["mkfs.exfat", "-n", label, path],
        "fat32" => vec!["mkfs.vfat", "-F", "32", "-n", label, path],
        "ntfs" => vec!["mkfs.ntfs", "-Q", "-F", "-L", label, path],
        "btrfs" => vec!["mkfs.btrfs", "-f", "-L", label, path],
        "xfs" => vec!["mkfs.xfs", "-f", "-L", label, path],
        _ => return None,
    };
    Some(v.into_iter().map(|s| s.to_string()).collect())
}

/// First partition path for a whole-disk erase:
/// sda -> sda1, nvme0n1 -> nvme0n1p1, mmcblk0 -> mmcblk0p1.
pub fn partition_path(disk_path: &str, n: u32) -> String {
    let base = disk_path.rsplit('/').next().unwrap_or(disk_path);
    if base.chars().last().map(|c| c.is_ascii_digit()).unwrap_or(false) {
        format!("{}p{}", disk_path, n)
    } else {
        format!("{}{}", disk_path, n)
    }
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The privileged erase script, run once via pkexec so the
/// user sees one authentication prompt. Whole disk: wipe
/// signatures, GPT with one partition, mkfs on it.
/// Partition: mkfs in place. All inputs are validated
/// before this is built (device path shape, label charset).
pub fn erase_script(dev: &Device, fstype: &str, label: &str) -> Result<String, String> {
    let label = validate_label(fstype, label)?;
    if !valid_device_path(&dev.path) {
        return Err("bad device path".into());
    }
    if dev.kind == "disk" {
        let part = partition_path(&dev.path, 1);
        let mkfs = mkfs_args(fstype, &label, &part).ok_or("unknown format")?;
        let mkfs_cmd = mkfs.iter().map(|a| sh_quote(a)).collect::<Vec<_>>().join(" ");
        Ok(format!(
            "set -e; wipefs -a {d}; printf 'label: gpt\\n, , L\\n' | sfdisk {d}; \
             partprobe {d} 2>/dev/null || true; udevadm settle 2>/dev/null || sleep 1; {mkfs}",
            d = sh_quote(&dev.path),
            mkfs = mkfs_cmd
        ))
    } else {
        let mkfs = mkfs_args(fstype, &label, &dev.path).ok_or("unknown format")?;
        Ok(mkfs.iter().map(|a| sh_quote(a)).collect::<Vec<_>>().join(" "))
    }
}

/// udisksctl argv for mount/unmount/eject (power-off).
pub fn udisks_args(action: &str, path: &str) -> Option<Vec<String>> {
    let verb = match action {
        "mount" => "mount",
        "unmount" => "unmount",
        "eject" => "power-off",
        _ => return None,
    };
    Some(vec![
        "udisksctl".into(),
        verb.into(),
        "-b".into(),
        path.into(),
    ])
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmartInfo {
    pub passed: Option<bool>,
    pub temp_c: Option<i64>,
    pub power_on_hours: Option<u64>,
    pub reallocated: Option<u64>,
    pub model: Option<String>,
    pub serial: Option<String>,
}

/// Parse `smartctl -j -a <dev>` (ATA + NVMe shapes).
pub fn parse_smart(json: &str) -> Result<SmartInfo, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("smartctl output: {}", e))?;
    let mut info = SmartInfo {
        passed: v.pointer("/smart_status/passed").and_then(|x| x.as_bool()),
        temp_c: v.pointer("/temperature/current").and_then(|x| x.as_i64()),
        power_on_hours: v.pointer("/power_on_time/hours").and_then(|x| x.as_u64()),
        model: s(&v, "model_name"),
        serial: s(&v, "serial_number"),
        ..Default::default()
    };
    if info.temp_c.is_none() {
        info.temp_c = v
            .pointer("/nvme_smart_health_information_log/temperature")
            .and_then(|x| x.as_i64());
    }
    if info.power_on_hours.is_none() {
        info.power_on_hours = v
            .pointer("/nvme_smart_health_information_log/power_on_hours")
            .and_then(|x| x.as_u64());
    }
    if let Some(table) = v
        .pointer("/ata_smart_attributes/table")
        .and_then(|x| x.as_array())
    {
        for row in table {
            if row.get("id").and_then(|x| x.as_u64()) == Some(5) {
                info.reallocated = row.pointer("/raw/value").and_then(|x| x.as_u64());
            }
        }
    }
    Ok(info)
}

/// Decimal units, like macOS Disk Utility (1 GB = 10^9).
pub fn fmt_bytes(n: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        format!("{} B", n)
    } else if v >= 100.0 {
        format!("{:.0} {}", v, UNITS[i])
    } else {
        format!("{:.1} {}", v, UNITS[i])
    }
}

/// Write then read back a test file in `dir`, returning
/// (write MB/s, read MB/s). The file is always removed.
/// Read speed may be page-cache assisted — the UI says so.
pub fn benchmark(dir: &std::path::Path, size: u64) -> Result<(f64, f64), String> {
    use std::io::{Read, Write};
    if !dir.is_dir() {
        return Err(format!("{} is not a folder", dir.display()));
    }
    let size = size.clamp(1 << 20, 512 << 20);
    let path = dir.join(format!(".markhor-disks-bench-{}", std::process::id()));
    let chunk = vec![0xA5u8; 1 << 20];
    let write_mbps = (|| -> Result<f64, String> {
        let mut f = std::fs::File::create(&path)
            .map_err(|e| format!("Cannot write test file in {}: {}", dir.display(), e))?;
        let t = std::time::Instant::now();
        let mut left = size;
        while left > 0 {
            let n = (left as usize).min(chunk.len());
            f.write_all(&chunk[..n]).map_err(|e| e.to_string())?;
            left -= n as u64;
        }
        f.sync_all().map_err(|e| e.to_string())?;
        Ok(size as f64 / 1e6 / t.elapsed().as_secs_f64().max(0.001))
    })();
    let read_mbps = write_mbps.and_then(|w| {
        let mut f = std::fs::File::open(&path).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 1 << 20];
        let t = std::time::Instant::now();
        let mut total = 0u64;
        loop {
            let n = f.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            total += n as u64;
        }
        if total != size {
            return Err(format!("Test file read back {} of {} bytes", total, size));
        }
        Ok((w, size as f64 / 1e6 / t.elapsed().as_secs_f64().max(0.001)))
    });
    let _ = std::fs::remove_file(&path);
    read_mbps
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"blockdevices":[
      {"name":"nvme0n1","path":"/dev/nvme0n1","size":512110190592,"type":"disk","fstype":null,"label":null,"mountpoints":[null],"rm":false,"ro":false,"model":"WD Black SN770","serial":"1234","children":[
        {"name":"nvme0n1p1","path":"/dev/nvme0n1p1","size":536870912,"type":"part","fstype":"vfat","label":"EFI","mountpoints":["/boot/efi"],"rm":false,"ro":false,"fsused":100000000,"fsuse%":"19%"},
        {"name":"nvme0n1p2","path":"/dev/nvme0n1p2","size":511000000000,"type":"part","fstype":"ext4","label":"rootfs","mountpoints":["/"],"rm":false,"ro":false,"fsused":200000000000,"fsuse%":39}
      ]},
      {"name":"sdb","path":"/dev/sdb","size":32010928128,"type":"disk","fstype":null,"label":null,"mountpoints":[null],"rm":true,"ro":false,"model":"SanDisk Ultra","children":[
        {"name":"sdb1","path":"/dev/sdb1","size":32000000000,"type":"part","fstype":"exfat","label":"BACKUP","mountpoints":["/run/media/demo/BACKUP"],"rm":true,"ro":false,"fsused":8000000000,"fsuse%":"25%"}
      ]}
    ]}"#;

    #[test]
    fn parses_lsblk_tree() {
        let devs = parse_lsblk(SAMPLE).unwrap();
        assert_eq!(devs.len(), 2);
        assert_eq!(devs[0].children.len(), 2);
        assert_eq!(devs[0].display_name(), "WD Black SN770");
        let root = find(&devs, "/dev/nvme0n1p2").unwrap();
        assert_eq!(root.display_name(), "rootfs");
        assert_eq!(root.mountpoint(), Some("/"));
        assert!((root.used_frac().unwrap() - 0.39).abs() < 0.01);
        let flat = flatten(&devs);
        assert_eq!(flat.len(), 5);
        assert_eq!(flat[3].1, 0);
        assert_eq!(flat[4].2, Some("/dev/sdb"));
        assert!(parse_lsblk("not json").is_err());
        assert!(parse_lsblk("{}").is_err());
    }

    #[test]
    fn system_disk_is_never_erasable() {
        let devs = parse_lsblk(SAMPLE).unwrap();
        let sources = system_sources(
            "/dev/nvme0n1p2 / ext4 rw 0 0\n/dev/nvme0n1p1 /boot/efi vfat rw 0 0\ntmpfs /run tmpfs rw 0 0\n",
            "Filename Type Size Used Priority\n",
        );
        assert_eq!(sources.len(), 2);
        for p in ["/dev/nvme0n1", "/dev/nvme0n1p1", "/dev/nvme0n1p2"] {
            assert!(is_system_device(p, &devs, &sources), "{}", p);
            let d = find(&devs, p).unwrap();
            assert!(erase_guard(d, &devs, &sources, &d.name).is_err(), "{}", p);
        }
        assert!(!is_system_device("/dev/sdb", &devs, &sources));
        assert!(!is_system_device("/dev/sdb1", &devs, &sources));
    }

    #[test]
    fn erase_guard_typed_and_mounted() {
        let devs = parse_lsblk(SAMPLE).unwrap();
        let sources = vec!["/dev/nvme0n1p2".to_string()];
        let usb = find(&devs, "/dev/sdb1").unwrap();
        assert!(erase_guard(usb, &devs, &sources, "sdb1").unwrap_err().contains("mounted"));
        let mut unmounted = usb.clone();
        unmounted.mountpoints.clear();
        assert!(erase_guard(&unmounted, &devs, &sources, "sdb").is_err());
        assert!(erase_guard(&unmounted, &devs, &sources, "").is_err());
        assert!(erase_guard(&unmounted, &devs, &sources, "sdb1").is_ok());
        let mut ro = unmounted.clone();
        ro.readonly = true;
        assert!(erase_guard(&ro, &devs, &sources, "sdb1").is_err());
    }

    #[test]
    fn labels_formats_and_scripts() {
        assert_eq!(validate_label("ext4", "My Disk").unwrap(), "My Disk");
        assert!(validate_label("fat32", "THISNAMEISTOOLONG").is_err());
        assert!(validate_label("ext4", "bad;rm -rf").is_err());
        assert!(validate_label("ext4", "  ").is_err());
        assert_eq!(partition_path("/dev/sda", 1), "/dev/sda1");
        assert_eq!(partition_path("/dev/nvme0n1", 1), "/dev/nvme0n1p1");
        assert_eq!(partition_path("/dev/mmcblk0", 2), "/dev/mmcblk0p2");
        let devs = parse_lsblk(SAMPLE).unwrap();
        let disk = find(&devs, "/dev/sdb").unwrap();
        let script = erase_script(disk, "exfat", "BACKUP").unwrap();
        assert!(script.contains("wipefs -a '/dev/sdb'"));
        assert!(script.contains("'mkfs.exfat' '-n' 'BACKUP' '/dev/sdb1'"));
        let part = find(&devs, "/dev/sdb1").unwrap();
        let script = erase_script(part, "ext4", "Data").unwrap();
        assert_eq!(script, "'mkfs.ext4' '-F' '-L' 'Data' '/dev/sdb1'");
        assert!(erase_script(part, "apfs", "Data").is_err());
        assert!(valid_device_path("/dev/sdb1"));
        assert!(!valid_device_path("/dev/../etc/passwd"));
        assert!(!valid_device_path("sdb1"));
        assert_eq!(udisks_args("eject", "/dev/sdb").unwrap()[1], "power-off");
        assert!(udisks_args("format", "/dev/sdb").is_none());
    }

    #[test]
    fn smart_parsers() {
        let ata = parse_smart(r#"{"model_name":"WDC WD10","serial_number":"X1",
          "smart_status":{"passed":true},"temperature":{"current":36},
          "power_on_time":{"hours":12345},
          "ata_smart_attributes":{"table":[{"id":5,"raw":{"value":2}},{"id":9,"raw":{"value":9}}]}}"#).unwrap();
        assert_eq!(ata.passed, Some(true));
        assert_eq!(ata.temp_c, Some(36));
        assert_eq!(ata.reallocated, Some(2));
        let nvme = parse_smart(r#"{"smart_status":{"passed":false},
          "nvme_smart_health_information_log":{"temperature":41,"power_on_hours":999}}"#).unwrap();
        assert_eq!(nvme.passed, Some(false));
        assert_eq!(nvme.temp_c, Some(41));
        assert_eq!(nvme.power_on_hours, Some(999));
        assert!(parse_smart("nope").is_err());
    }

    #[test]
    fn fmt_and_benchmark() {
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1_500_000), "1.5 MB");
        assert_eq!(fmt_bytes(512_110_190_592), "512 GB");
        let dir = std::env::temp_dir().join(format!("markhor-disks-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, r) = benchmark(&dir, 4 << 20).unwrap();
        assert!(w > 0.0 && r > 0.0);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "test file cleaned up");
        assert!(benchmark(&dir.join("missing"), 4 << 20).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
