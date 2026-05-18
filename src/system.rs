use std::process::Command;
use std::time::Instant;

use sysinfo::{
    Components, CpuRefreshKind, Disks, MemoryRefreshKind, Networks, ProcessRefreshKind,
    ProcessesToUpdate, RefreshKind, System,
};

#[derive(Debug, Clone)]
pub struct ProcessRow {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub cmd: String,
    pub cpu: f32,
    pub memory: u64,
    pub disk_read: u64,
    pub disk_write: u64,
    pub user: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone)]
pub struct DiskRow {
    pub mount: String,
    pub fs: String,
    pub total: u64,
    pub available: u64,
    pub read_bytes_per_sec: u64,
    pub write_bytes_per_sec: u64,
}

#[derive(Debug, Clone)]
pub struct NetRow {
    pub name: String,
    pub rx_per_sec: u64,
    pub tx_per_sec: u64,
    pub rx_total: u64,
    pub tx_total: u64,
}

#[derive(Debug, Clone, Default)]
pub struct BatteryInfo {
    pub charge_pct: Option<f32>,
    pub state: Option<String>,
    pub time_remaining: Option<String>,
    pub cycle_count: Option<u32>,
    pub source: Option<String>,
    /// Current measured capacity (mAh) — proxy for current charge level.
    pub current_capacity_mah: Option<u32>,
    /// Maximum capacity the battery can hold today (mAh).
    pub max_capacity_mah: Option<u32>,
    /// Design capacity from the factory (mAh).
    pub design_capacity_mah: Option<u32>,
    /// Health = MaxCapacity / DesignCapacity as a 0..1 ratio (when both known).
    pub health_ratio: Option<f32>,
}

pub fn battery_info() -> Option<BatteryInfo> {
    let out = Command::new("pmset").args(["-g", "batt"]).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let mut info = BatteryInfo::default();
    let mut found = false;
    for line in s.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("Now drawing from '") {
            if let Some(end) = rest.find('\'') {
                info.source = Some(rest[..end].to_string());
            }
        } else if let Some(pct_idx) = line.find('%') {
            // Lines look like: "-InternalBattery-0 (id=...) 87%; discharging; 4:12 remaining present: true"
            let pre = &line[..pct_idx];
            if let Some(num) = pre.rsplit(|c: char| !c.is_ascii_digit()).next()
                && let Ok(p) = num.parse::<f32>() {
                    info.charge_pct = Some(p);
                    found = true;
                }
            let after = &line[pct_idx + 1..];
            let parts: Vec<&str> = after.split(';').map(str::trim).collect();
            if let Some(state) = parts.first()
                && !state.is_empty() {
                    info.state = Some(state.to_string());
                }
            if let Some(rem) = parts.get(1) {
                let r = rem.trim();
                if !r.is_empty() && r != "(no estimate)" {
                    info.time_remaining = Some(
                        r.split_whitespace()
                            .next()
                            .unwrap_or(r)
                            .to_string(),
                    );
                }
            }
        }
    }
    // Battery cycle count + health via ioreg AppleSmartBattery.
    // Modern macOS uses `AppleRawMaxCapacity` / `DesignCapacity` keys.
    if let Ok(out) = Command::new("ioreg")
        .args(["-r", "-d", "1", "-w", "0", "-c", "AppleSmartBattery"])
        .output()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        info.cycle_count = parse_ioreg_field(&s, "CycleCount").map(|v| v as u32);
        info.current_capacity_mah = parse_ioreg_field(&s, "AppleRawCurrentCapacity")
            .or_else(|| parse_ioreg_field(&s, "CurrentCapacity"))
            .map(|v| v as u32);
        info.max_capacity_mah = parse_ioreg_field(&s, "AppleRawMaxCapacity")
            .or_else(|| parse_ioreg_field(&s, "MaxCapacity"))
            .map(|v| v as u32);
        info.design_capacity_mah = parse_ioreg_field(&s, "DesignCapacity").map(|v| v as u32);
        if let (Some(m), Some(d)) = (info.max_capacity_mah, info.design_capacity_mah) {
            if d > 0 {
                info.health_ratio = Some(m as f32 / d as f32);
            }
        }
    }
    if found || info.source.is_some() {
        Some(info)
    } else {
        None
    }
}

#[derive(Debug, Clone, Default)]
pub struct GpuStats {
    pub device_util: Option<f32>,
    pub renderer_util: Option<f32>,
    pub tiler_util: Option<f32>,
    pub allocated_bytes: Option<u64>,
    pub in_use_bytes: Option<u64>,
}

/// Return true if the current process is running as the root user (euid == 0).
pub fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

#[derive(Debug, Clone)]
pub struct CpuCluster {
    pub label: String,
    pub start: usize,
    pub count: usize,
}

/// On Apple Silicon, sysctl exposes `hw.perflevel0.logicalcpu` (P-cores) and
/// `hw.perflevel1.logicalcpu` (E-cores) in that order. We use those to label
/// the CPU display. Returns an empty vec on Intel / non-macOS so the caller
/// falls back to a single ungrouped section.
pub fn detect_cpu_clusters() -> Vec<CpuCluster> {
    let read = |key: &str| -> Option<usize> {
        let out = Command::new("sysctl").args(["-n", key]).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout);
        s.trim().parse().ok()
    };
    let perf = read("hw.perflevel0.logicalcpu");
    let eff = read("hw.perflevel1.logicalcpu");
    match (perf, eff) {
        (Some(p), Some(e)) if p > 0 && e > 0 => vec![
            CpuCluster {
                label: format!("Performance ({p})"),
                start: 0,
                count: p,
            },
            CpuCluster {
                label: format!("Efficiency ({e})"),
                start: p,
                count: e,
            },
        ],
        (Some(p), _) if p > 0 => vec![CpuCluster {
            label: format!("Performance ({p})"),
            start: 0,
            count: p,
        }],
        _ => Vec::new(),
    }
}

#[derive(Debug, Clone, Default)]
pub struct VmStats {
    pub page_size_bytes: u64,
    pub free_pages: u64,
    pub active_pages: u64,
    pub inactive_pages: u64,
    pub wired_pages: u64,
    pub compressed_pages: u64,
    pub pageins_total: u64,
    pub pageouts_total: u64,
    pub swapins_total: u64,
    pub swapouts_total: u64,
}

impl VmStats {
    pub fn read() -> Option<Self> {
        let out = Command::new("vm_stat").output().ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout);
        let mut vm = VmStats::default();
        for line in s.lines() {
            if let Some(rest) = line.strip_prefix("Mach Virtual Memory Statistics:") {
                if let Some(idx) = rest.find("page size of ") {
                    let tail = &rest[idx + 13..];
                    if let Some(num) = tail.split_whitespace().next()
                        && let Ok(p) = num.parse() {
                            vm.page_size_bytes = p;
                        }
                }
            } else if let Some((label, value)) = line.split_once(':') {
                let v = value.trim().trim_end_matches('.').replace(',', "");
                let n: u64 = v.parse().unwrap_or(0);
                match label.trim() {
                    "Pages free" => vm.free_pages = n,
                    "Pages active" => vm.active_pages = n,
                    "Pages inactive" => vm.inactive_pages = n,
                    "Pages wired down" => vm.wired_pages = n,
                    "Pages occupied by compressor" => vm.compressed_pages = n,
                    "Pageins" => vm.pageins_total = n,
                    "Pageouts" => vm.pageouts_total = n,
                    "Swapins" => vm.swapins_total = n,
                    "Swapouts" => vm.swapouts_total = n,
                    _ => {}
                }
            }
        }
        if vm.page_size_bytes == 0 {
            return None;
        }
        Some(vm)
    }

    /// Read `kern.memorystatus_vm_pressure_level` and return a human label.
    /// macOS encodes this as 1 = normal, 2 = warn, 4 = critical.
    pub fn pressure_level() -> Option<(u8, &'static str)> {
        let out = Command::new("sysctl")
            .args(["-n", "kern.memorystatus_vm_pressure_level"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let raw: u8 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
        let label = match raw {
            1 => "normal",
            2 => "warn",
            4 => "critical",
            _ => "unknown",
        };
        Some((raw, label))
    }

    pub fn wired_bytes(&self) -> u64 {
        self.wired_pages.saturating_mul(self.page_size_bytes)
    }
    pub fn compressed_bytes(&self) -> u64 {
        self.compressed_pages.saturating_mul(self.page_size_bytes)
    }

    #[cfg(test)]
    fn parse_for_test(s: &str) -> Option<Self> {
        let mut vm = VmStats::default();
        for line in s.lines() {
            if let Some(rest) = line.strip_prefix("Mach Virtual Memory Statistics:") {
                if let Some(idx) = rest.find("page size of ") {
                    let tail = &rest[idx + 13..];
                    if let Some(num) = tail.split_whitespace().next()
                        && let Ok(p) = num.parse() {
                            vm.page_size_bytes = p;
                        }
                }
            } else if let Some((label, value)) = line.split_once(':') {
                let v = value.trim().trim_end_matches('.').replace(',', "");
                let n: u64 = v.parse().unwrap_or(0);
                match label.trim() {
                    "Pages free" => vm.free_pages = n,
                    "Pages active" => vm.active_pages = n,
                    "Pages inactive" => vm.inactive_pages = n,
                    "Pages wired down" => vm.wired_pages = n,
                    "Pages occupied by compressor" => vm.compressed_pages = n,
                    "Pageins" => vm.pageins_total = n,
                    "Pageouts" => vm.pageouts_total = n,
                    "Swapins" => vm.swapins_total = n,
                    "Swapouts" => vm.swapouts_total = n,
                    _ => {}
                }
            }
        }
        if vm.page_size_bytes == 0 {
            return None;
        }
        Some(vm)
    }
}

fn send_signal(pid: u32, sig: nix::sys::signal::Signal) -> anyhow::Result<()> {
    use nix::sys::signal::kill;
    use nix::unistd::Pid as NixPid;
    kill(NixPid::from_raw(pid as i32), sig)
        .map_err(|e| anyhow::anyhow!("kill pid {pid} ({sig:?}) failed: {e}"))
}

fn parse_ioreg_field(s: &str, field: &str) -> Option<i64> {
    let needle = format!("\"{field}\"=");
    let idx = s.find(&needle)?;
    let rest = &s[idx + needle.len()..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '-'))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

pub struct SystemSnapshot {
    pub sys: System,
    pub disks: Disks,
    pub networks: Networks,
    pub components: Components,
    pub host_name: Option<String>,
    pub os_name: Option<String>,
    pub os_version: Option<String>,
    pub kernel_version: Option<String>,
    pub cpu_brand: String,
    pub physical_core_count: usize,
    pub logical_core_count: usize,
    pub last_refresh: Instant,
    pub refresh_interval_secs: f64,
}

impl SystemSnapshot {
    pub fn new() -> Self {
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything())
                .with_processes(ProcessRefreshKind::everything()),
        );
        sys.refresh_all();
        let disks = Disks::new_with_refreshed_list();
        let networks = Networks::new_with_refreshed_list();
        let components = Components::new_with_refreshed_list();

        let host_name = System::host_name();
        let os_name = System::name();
        let os_version = System::os_version();
        let kernel_version = System::kernel_version();
        let cpu_brand = sys.cpus().first().map(|c| c.brand().to_string()).unwrap_or_default();
        let logical_core_count = sys.cpus().len();
        let physical_core_count = sys.physical_core_count().unwrap_or(logical_core_count);

        Self {
            sys,
            disks,
            networks,
            components,
            host_name,
            os_name,
            os_version,
            kernel_version,
            cpu_brand,
            physical_core_count,
            logical_core_count,
            last_refresh: Instant::now(),
            refresh_interval_secs: 1.0,
        }
    }

    /// Full refresh including the heavy `refresh_processes` walk. Use
    /// `refresh_light()` to skip processes when the caller doesn't need
    /// them — that's ~5x cheaper on a busy system.
    pub fn refresh(&mut self) {
        self.refresh_inner(true);
    }

    /// Refresh CPU + memory + disks + networks but skip the (expensive)
    /// process table walk. Call this on tabs that don't render processes,
    /// then call `refresh()` once when the user navigates to Processes.
    pub fn refresh_light(&mut self) {
        self.refresh_inner(false);
    }

    fn refresh_inner(&mut self, with_processes: bool) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_refresh).as_secs_f64().max(0.001);
        self.refresh_interval_secs = dt;
        self.last_refresh = now;

        self.sys
            .refresh_cpu_specifics(CpuRefreshKind::everything());
        self.sys
            .refresh_memory_specifics(MemoryRefreshKind::everything());
        if with_processes {
            self.sys.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::everything(),
            );
        }
        self.disks.refresh(true);
        self.networks.refresh(true);
        self.components.refresh(true);
    }

    pub fn global_cpu(&self) -> f32 {
        self.sys.global_cpu_usage()
    }

    pub fn per_cpu(&self) -> Vec<f32> {
        self.sys.cpus().iter().map(|c| c.cpu_usage()).collect()
    }

    pub fn cpu_freqs_mhz(&self) -> Vec<u64> {
        self.sys.cpus().iter().map(|c| c.frequency()).collect()
    }

    pub fn memory_used_pct(&self) -> f32 {
        let total = self.sys.total_memory();
        if total == 0 {
            return 0.0;
        }
        self.sys.used_memory() as f32 / total as f32 * 100.0
    }

    pub fn swap_used_pct(&self) -> f32 {
        let total = self.sys.total_swap();
        if total == 0 {
            return 0.0;
        }
        self.sys.used_swap() as f32 / total as f32 * 100.0
    }

    pub fn memory_total(&self) -> u64 {
        self.sys.total_memory()
    }
    pub fn memory_used(&self) -> u64 {
        self.sys.used_memory()
    }
    pub fn memory_available(&self) -> u64 {
        self.sys.available_memory()
    }
    pub fn memory_free(&self) -> u64 {
        self.sys.free_memory()
    }
    pub fn swap_total(&self) -> u64 {
        self.sys.total_swap()
    }
    pub fn swap_used(&self) -> u64 {
        self.sys.used_swap()
    }

    pub fn load_average(&self) -> (f64, f64, f64) {
        let la = System::load_average();
        (la.one, la.five, la.fifteen)
    }

    pub fn uptime_secs(&self) -> u64 {
        System::uptime()
    }

    pub fn processes(&self) -> Vec<ProcessRow> {
        let dt = self.refresh_interval_secs.max(0.001);
        self.sys
            .processes()
            .iter()
            .map(|(pid, p)| {
                let du = p.disk_usage();
                let read_per_sec = (du.read_bytes as f64 / dt) as u64;
                let write_per_sec = (du.written_bytes as f64 / dt) as u64;
                ProcessRow {
                    pid: pid.as_u32(),
                    ppid: p.parent().map(|p| p.as_u32()).unwrap_or(0),
                    name: p.name().to_string_lossy().into_owned(),
                    cmd: p
                        .cmd()
                        .iter()
                        .map(|s| s.to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join(" "),
                    cpu: p.cpu_usage(),
                    memory: p.memory(),
                    disk_read: read_per_sec,
                    disk_write: write_per_sec,
                    user: p.user_id().map(|uid| format!("{:?}", uid)),
                    status: format!("{:?}", p.status()),
                }
            })
            .collect()
    }

    pub fn disks(&self) -> Vec<DiskRow> {
        let dt = self.refresh_interval_secs.max(0.001);
        self.disks
            .iter()
            .map(|d| {
                let u = d.usage();
                DiskRow {
                    mount: d.mount_point().display().to_string(),
                    fs: d.file_system().to_string_lossy().into_owned(),
                    total: d.total_space(),
                    available: d.available_space(),
                    read_bytes_per_sec: (u.read_bytes as f64 / dt) as u64,
                    write_bytes_per_sec: (u.written_bytes as f64 / dt) as u64,
                }
            })
            .collect()
    }

    pub fn networks(&self) -> Vec<NetRow> {
        let dt = self.refresh_interval_secs.max(0.001);
        self.networks
            .iter()
            .map(|(name, data)| NetRow {
                name: name.to_string(),
                rx_per_sec: (data.received() as f64 / dt) as u64,
                tx_per_sec: (data.transmitted() as f64 / dt) as u64,
                rx_total: data.total_received(),
                tx_total: data.total_transmitted(),
            })
            .collect()
    }

    pub fn process_count(&self) -> usize {
        self.sys.processes().len()
    }

    pub fn gpu_stats(&self) -> Option<GpuStats> {
        let out = Command::new("ioreg")
            .args(["-r", "-d", "1", "-w", "0", "-c", "IOAccelerator"])
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout);
        let device = parse_ioreg_field(&s, "Device Utilization %");
        let renderer = parse_ioreg_field(&s, "Renderer Utilization %");
        let tiler = parse_ioreg_field(&s, "Tiler Utilization %");
        let mem_alloc = parse_ioreg_field(&s, "Alloc system memory");
        let mem_use = parse_ioreg_field(&s, "In use system memory");
        if device.is_none() && renderer.is_none() && tiler.is_none() {
            return None;
        }
        Some(GpuStats {
            device_util: device.map(|v| v as f32),
            renderer_util: renderer.map(|v| v as f32),
            tiler_util: tiler.map(|v| v as f32),
            allocated_bytes: mem_alloc.map(|v| v as u64),
            in_use_bytes: mem_use.map(|v| v as u64),
        })
    }

    pub fn kill_process(&self, pid: u32, force: bool) -> anyhow::Result<()> {
        let sig = if force {
            nix::sys::signal::Signal::SIGKILL
        } else {
            nix::sys::signal::Signal::SIGTERM
        };
        send_signal(pid, sig)
    }

    pub fn suspend_process(&self, pid: u32) -> anyhow::Result<()> {
        send_signal(pid, nix::sys::signal::Signal::SIGSTOP)
    }

    pub fn continue_process(&self, pid: u32) -> anyhow::Result<()> {
        send_signal(pid, nix::sys::signal::Signal::SIGCONT)
    }

    pub fn renice(&self, pid: u32, nice: i32) -> anyhow::Result<()> {
        if !(-20..=20).contains(&nice) {
            anyhow::bail!("nice value out of range (-20..=20): {nice}");
        }
        // setpriority(PRIO_PROCESS, who, nice) → 0 on success, -1 on error.
        // setpriority returns -1 also for a valid -1 nice value, so we have to
        // distinguish via errno: clear, call, then check errno.
        unsafe {
            *libc::__error() = 0;
            let r = libc::setpriority(libc::PRIO_PROCESS, pid, nice);
            if r == -1 {
                let err = *libc::__error();
                if err != 0 {
                    let msg = std::ffi::CStr::from_ptr(libc::strerror(err))
                        .to_string_lossy()
                        .into_owned();
                    anyhow::bail!("setpriority(pid {pid}, nice {nice}) failed: {msg}");
                }
            }
        }
        Ok(())
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
Mach Virtual Memory Statistics: (page size of 16384 bytes)
Pages free:                              159542.
Pages active:                            264540.
Pages inactive:                          212347.
Pages wired down:                        201234.
Pages occupied by compressor:            53401.
Pageins:                                 18723.
Pageouts:                                42.
Swapins:                                 0.
Swapouts:                                0.
";

    #[test]
    fn vm_stat_parses_known_fields() {
        let vm = VmStats::parse_for_test(SAMPLE).expect("should parse");
        assert_eq!(vm.page_size_bytes, 16384);
        assert_eq!(vm.free_pages, 159542);
        assert_eq!(vm.active_pages, 264540);
        assert_eq!(vm.wired_pages, 201234);
        assert_eq!(vm.compressed_pages, 53401);
        assert_eq!(vm.pageins_total, 18723);
        assert_eq!(vm.swapins_total, 0);
        assert_eq!(vm.wired_bytes(), 201234u64 * 16384);
        assert_eq!(vm.compressed_bytes(), 53401u64 * 16384);
    }

    #[test]
    fn vm_stat_returns_none_without_header() {
        // No page-size header means the wrapper can't be sure the rest is real.
        assert!(VmStats::parse_for_test("Pages free: 1.\n").is_none());
    }

    #[test]
    fn parse_ioreg_field_extracts_positive_integer() {
        let s = r#"
{"PerformanceStatistics" = {"Device Utilization %"=42,"Renderer Utilization %"=7,"Tiler Utilization %"=3,"Alloc system memory"=1234567}}
"#;
        assert_eq!(parse_ioreg_field(s, "Device Utilization %"), Some(42));
        assert_eq!(parse_ioreg_field(s, "Renderer Utilization %"), Some(7));
        assert_eq!(parse_ioreg_field(s, "Alloc system memory"), Some(1_234_567));
    }

    #[test]
    fn parse_ioreg_field_extracts_negative_integer() {
        let s = r#""SomeMetric"=-5"#;
        assert_eq!(parse_ioreg_field(s, "SomeMetric"), Some(-5));
    }

    #[test]
    fn parse_ioreg_field_returns_none_when_missing() {
        let s = r#""Other"=99"#;
        assert!(parse_ioreg_field(s, "Missing").is_none());
    }

    #[test]
    fn parse_ioreg_field_returns_none_for_non_integer_value() {
        let s = r#""SomeMetric"=abc"#;
        assert!(parse_ioreg_field(s, "SomeMetric").is_none());
    }

    #[test]
    fn is_root_matches_actual_uid() {
        // is_root() should agree with whatever libc reports for the current
        // effective uid — uid 0 ⇒ true, anything else ⇒ false. The test
        // doesn't care which case we're in, just that the two stay aligned.
        let expected = unsafe { libc::geteuid() } == 0;
        assert_eq!(is_root(), expected);
    }
}
