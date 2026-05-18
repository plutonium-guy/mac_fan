use anyhow::Result;
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    },
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{Terminal, backend::Backend, backend::CrosstermBackend};
use std::{
    io::stdout,
    time::{Duration, Instant},
};

use crate::{
    smc::{FanInfo, PowerInfo, Smc, TempReading},
    state::{self, PersistedState},
    system::{BatteryInfo, GpuStats, SystemSnapshot, battery_info},
    ui,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Fans,
    Cpu,
    Memory,
    Disk,
    Processes,
    Temps,
    Power,
}

impl Tab {
    pub fn all() -> &'static [Tab] {
        &[
            Tab::Overview,
            Tab::Fans,
            Tab::Cpu,
            Tab::Memory,
            Tab::Disk,
            Tab::Processes,
            Tab::Temps,
            Tab::Power,
        ]
    }
    pub fn title(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Fans => "Fans",
            Tab::Cpu => "CPU",
            Tab::Memory => "Memory",
            Tab::Disk => "Disk/Net",
            Tab::Processes => "Processes",
            Tab::Temps => "Temps",
            Tab::Power => "Power",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ReniceState {
    pub pid: u32,
    pub name: String,
    pub buf: String,
}

#[derive(Debug, Clone)]
pub struct FanTargetState {
    pub fan_index: u8,
    pub min: f32,
    pub max: f32,
    pub buf: String,
}

#[derive(Debug, Clone)]
pub struct NetworkOverlay {
    pub lines: Vec<String>,
    pub scroll: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProcessDetail {
    pub pid: u32,
    pub name: String,
    pub summary: Vec<String>,
    pub lsof_lines: Vec<String>,
    pub scroll: usize,
    pub error: Option<String>,
    /// Case-insensitive substring filter applied to `lsof_lines`. Empty means
    /// show all rows. Edited via the `/` key while the overlay is open.
    pub search: String,
    /// True while the user is typing in the search prompt.
    pub search_input: bool,
}

#[derive(Debug, Clone)]
pub struct PendingAction {
    pub pid: u32,
    pub name: String,
    pub kind: ActionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    Term,
    Kill,
    Suspend,
    Continue,
}

impl ActionKind {
    pub fn label(self) -> &'static str {
        match self {
            ActionKind::Term => "SIGTERM (-15)",
            ActionKind::Kill => "SIGKILL (-9)",
            ActionKind::Suspend => "SIGSTOP (pause)",
            ActionKind::Continue => "SIGCONT (resume)",
        }
    }
    pub fn destructive(self) -> bool {
        matches!(self, ActionKind::Term | ActionKind::Kill)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessSort {
    Cpu,
    Memory,
    Pid,
    Name,
    DiskRead,
    DiskWrite,
}

impl ProcessSort {
    pub fn label(self) -> &'static str {
        match self {
            ProcessSort::Cpu => "CPU%",
            ProcessSort::Memory => "MEM",
            ProcessSort::Pid => "PID",
            ProcessSort::Name => "NAME",
            ProcessSort::DiskRead => "READ/s",
            ProcessSort::DiskWrite => "WRITE/s",
        }
    }
    pub fn next(self) -> Self {
        match self {
            ProcessSort::Cpu => ProcessSort::Memory,
            ProcessSort::Memory => ProcessSort::DiskRead,
            ProcessSort::DiskRead => ProcessSort::DiskWrite,
            ProcessSort::DiskWrite => ProcessSort::Pid,
            ProcessSort::Pid => ProcessSort::Name,
            ProcessSort::Name => ProcessSort::Cpu,
        }
    }
}

pub struct App {
    pub tab: Tab,
    pub system: SystemSnapshot,
    pub smc: Option<Smc>,
    pub smc_error: Option<String>,
    pub fans: Vec<FanInfo>,
    pub temps: Vec<TempReading>,
    pub gpu: Option<GpuStats>,
    pub history_gpu: Vec<f32>,
    pub power: PowerInfo,
    pub history_power: Vec<f32>,
    pub history_cpu_watts: Vec<f32>,
    pub history_gpu_watts: Vec<f32>,
    pub history_gpu_mem: Vec<f32>,
    pub history_net: std::collections::HashMap<String, (Vec<f32>, Vec<f32>)>, // name -> (rx_per_sec, tx_per_sec)
    pub history_disk: std::collections::HashMap<String, (Vec<f32>, Vec<f32>)>, // mount -> (read_per_sec, write_per_sec)
    pub battery: Option<BatteryInfo>,
    pub last_refresh: Instant,
    pub refresh_interval: Duration,
    pub process_sort: ProcessSort,
    pub process_filter: String,
    pub process_selected: usize,
    pub process_scroll: usize,
    pub process_selected_pid: Option<u32>,
    pub history_cpu: Vec<f32>,
    pub history_cpu_per_core: Vec<Vec<f32>>,
    pub history_cpu_per_cluster: Vec<Vec<f32>>,
    pub history_mem: Vec<f32>,
    pub history_fan: Vec<Vec<f32>>,
    pub history_temp: Vec<f32>,
    pub status_message: Option<(String, Instant)>,
    pub paused: bool,
    pub fan_selected: usize,
    pub show_help: bool,
    pub filter_input: bool,
    pub renice_input: Option<ReniceState>,
    pub fan_target_input: Option<FanTargetState>,
    pub pending_action: Option<PendingAction>,
    pub process_detail: Option<ProcessDetail>,
    pub network_overlay: Option<NetworkOverlay>,
    pub alert_temp: f32,
    pub alert_cpu: f32,
    pub notifications: bool,
    pub last_notified: Option<Instant>,
    pub alert_active: bool,
    pub state_path: std::path::PathBuf,
    pub process_tree: bool,
    pub theme: crate::theme::Theme,
    pub cpu_clusters: Vec<crate::system::CpuCluster>,
    pub pinned_pids: std::collections::HashSet<u32>,
    pub vm_stats: Option<crate::system::VmStats>,
    pub prev_vm_stats: Option<crate::system::VmStats>,
    pub paging_per_sec: PagingRates,
    /// Cached `kern.memorystatus_vm_pressure_level` result. Refreshed on the
    /// tick, not on every render, so renders don't spawn `sysctl`.
    pub pressure: Option<(u8, &'static str)>,
    pub gpu_mem_peak: u64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PagingRates {
    pub pageins: f32,
    pub pageouts: f32,
    pub swapins: f32,
    pub swapouts: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct AppOptions {
    pub refresh_ms: u64,
    pub alert_temp: f32,
    pub alert_cpu: f32,
    pub keep_awake: bool,
    pub notifications: bool,
}

impl Tab {
    pub fn from_key(s: &str) -> Option<Tab> {
        match s {
            "overview" => Some(Tab::Overview),
            "fans" => Some(Tab::Fans),
            "cpu" => Some(Tab::Cpu),
            "memory" => Some(Tab::Memory),
            "disk" => Some(Tab::Disk),
            "processes" => Some(Tab::Processes),
            "temps" => Some(Tab::Temps),
            "power" => Some(Tab::Power),
            _ => None,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Tab::Overview => "overview",
            Tab::Fans => "fans",
            Tab::Cpu => "cpu",
            Tab::Memory => "memory",
            Tab::Disk => "disk",
            Tab::Processes => "processes",
            Tab::Temps => "temps",
            Tab::Power => "power",
        }
    }
}

impl ProcessSort {
    pub fn from_key(s: &str) -> Option<Self> {
        match s {
            "cpu" => Some(ProcessSort::Cpu),
            "memory" => Some(ProcessSort::Memory),
            "pid" => Some(ProcessSort::Pid),
            "name" => Some(ProcessSort::Name),
            "read" => Some(ProcessSort::DiskRead),
            "write" => Some(ProcessSort::DiskWrite),
            _ => None,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            ProcessSort::Cpu => "cpu",
            ProcessSort::Memory => "memory",
            ProcessSort::Pid => "pid",
            ProcessSort::Name => "name",
            ProcessSort::DiskRead => "read",
            ProcessSort::DiskWrite => "write",
        }
    }
}

impl App {
    pub fn new(opts: AppOptions) -> Self {
        let (smc, smc_error) = match Smc::open() {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(format!("{e}"))),
        };
        let state_path = state::state_path();
        let persisted = state::load(&state_path);
        let initial_tab = persisted
            .last_tab
            .as_deref()
            .and_then(Tab::from_key)
            .unwrap_or(Tab::Overview);
        let initial_sort = persisted
            .process_sort
            .as_deref()
            .and_then(ProcessSort::from_key)
            .unwrap_or(ProcessSort::Cpu);
        let initial_filter = persisted.process_filter.clone().unwrap_or_default();
        let alert_temp = persisted.alert_temp.unwrap_or(opts.alert_temp);
        let alert_cpu = persisted.alert_cpu.unwrap_or(opts.alert_cpu);
        let pinned_pids: std::collections::HashSet<u32> =
            persisted.pinned_pids.iter().copied().collect();
        let mut s = Self {
            tab: initial_tab,
            system: SystemSnapshot::new(),
            smc,
            smc_error,
            fans: Vec::new(),
            temps: Vec::new(),
            gpu: None,
            history_gpu: Vec::new(),
            power: PowerInfo::default(),
            history_power: Vec::new(),
            history_cpu_watts: Vec::new(),
            history_gpu_watts: Vec::new(),
            history_gpu_mem: Vec::new(),
            history_net: std::collections::HashMap::new(),
            history_disk: std::collections::HashMap::new(),
            battery: None,
            last_refresh: Instant::now() - Duration::from_secs(10),
            refresh_interval: Duration::from_millis(opts.refresh_ms),
            process_sort: initial_sort,
            process_filter: initial_filter,
            process_selected: 0,
            process_scroll: 0,
            process_selected_pid: None,
            history_cpu: Vec::new(),
            history_cpu_per_core: Vec::new(),
            history_cpu_per_cluster: Vec::new(),
            history_mem: Vec::new(),
            history_fan: Vec::new(),
            history_temp: Vec::new(),
            status_message: None,
            paused: false,
            fan_selected: 0,
            show_help: false,
            filter_input: false,
            renice_input: None,
            fan_target_input: None,
            pending_action: None,
            process_detail: None,
            network_overlay: None,
            alert_temp,
            alert_cpu,
            notifications: opts.notifications,
            last_notified: None,
            alert_active: false,
            state_path,
            process_tree: false,
            theme: crate::theme::Theme::from_env(),
            cpu_clusters: crate::system::detect_cpu_clusters(),
            pinned_pids,
            vm_stats: None,
            prev_vm_stats: None,
            paging_per_sec: PagingRates::default(),
            pressure: None,
            gpu_mem_peak: 0,
        };
        s.refresh();
        s
    }

    pub fn refresh(&mut self) {
        // Process-table walk is the most expensive part of a sysinfo refresh
        // (~80% of total). Skip it on tabs that don't render processes;
        // refresh fully when the user is actually looking at the list.
        if self.tab == Tab::Processes {
            self.system.refresh();
        } else {
            self.system.refresh_light();
        }
        if let Some(smc) = &self.smc {
            self.power = smc.power();
            let watts = self.power.system_watts.unwrap_or(0.0);
            self.history_power.push(watts);
            self.history_cpu_watts.push(self.power.cpu_watts.unwrap_or(0.0));
            self.history_gpu_watts.push(self.power.gpu_watts.unwrap_or(0.0));
            for h in [
                &mut self.history_power,
                &mut self.history_cpu_watts,
                &mut self.history_gpu_watts,
            ] {
                if h.len() > 240 {
                    let n = h.len() - 240;
                    h.drain(..n);
                }
            }
            if let Ok(fans) = smc.fans() {
                if self.history_fan.len() != fans.len() {
                    self.history_fan = vec![Vec::new(); fans.len()];
                }
                for (i, f) in fans.iter().enumerate() {
                    let v = f.actual.unwrap_or(0.0);
                    self.history_fan[i].push(v);
                    if self.history_fan[i].len() > 240 {
                        let n = self.history_fan[i].len() - 240;
                        self.history_fan[i].drain(..n);
                    }
                }
                self.fans = fans;
            }
            self.temps = smc.temperatures();
            let max_temp = self
                .temps
                .iter()
                .map(|t| t.celsius)
                .fold(0.0f32, f32::max);
            self.history_temp.push(max_temp);
            if self.history_temp.len() > 240 {
                let n = self.history_temp.len() - 240;
                self.history_temp.drain(..n);
            }
        }
        let cpu = self.system.global_cpu();
        let mem = self.system.memory_used_pct();
        self.history_cpu.push(cpu);
        self.history_mem.push(mem);
        let per_core = self.system.per_cpu();
        if self.history_cpu_per_core.len() != per_core.len() {
            self.history_cpu_per_core = vec![Vec::new(); per_core.len()];
        }
        for (i, v) in per_core.iter().enumerate() {
            self.history_cpu_per_core[i].push(*v);
            if self.history_cpu_per_core[i].len() > 64 {
                let n = self.history_cpu_per_core[i].len() - 64;
                self.history_cpu_per_core[i].drain(..n);
            }
        }
        if !self.cpu_clusters.is_empty() {
            if self.history_cpu_per_cluster.len() != self.cpu_clusters.len() {
                self.history_cpu_per_cluster = vec![Vec::new(); self.cpu_clusters.len()];
            }
            for (i, cluster) in self.cpu_clusters.iter().enumerate() {
                let end = (cluster.start + cluster.count).min(per_core.len());
                let slice = &per_core[cluster.start..end];
                let avg = if slice.is_empty() {
                    0.0
                } else {
                    slice.iter().sum::<f32>() / slice.len() as f32
                };
                self.history_cpu_per_cluster[i].push(avg);
                if self.history_cpu_per_cluster[i].len() > 240 {
                    let n = self.history_cpu_per_cluster[i].len() - 240;
                    self.history_cpu_per_cluster[i].drain(..n);
                }
            }
        }
        self.gpu = self.system.gpu_stats();
        if let Some(g) = &self.gpu
            && let Some(in_use) = g.in_use_bytes
                && in_use > self.gpu_mem_peak {
                    self.gpu_mem_peak = in_use;
                }
        self.prev_vm_stats = self.vm_stats.take();
        self.vm_stats = crate::system::VmStats::read();
        // Cache the pressure level here so render paths never spawn sysctl.
        self.pressure = crate::system::VmStats::pressure_level();
        let dt = self.system.refresh_interval_secs.max(0.001) as f32;
        if let (Some(now), Some(prev)) = (&self.vm_stats, &self.prev_vm_stats) {
            let delta = |n: u64, p: u64| -> f32 {
                ((n.saturating_sub(p)) as f32) / dt
            };
            self.paging_per_sec = PagingRates {
                pageins: delta(now.pageins_total, prev.pageins_total),
                pageouts: delta(now.pageouts_total, prev.pageouts_total),
                swapins: delta(now.swapins_total, prev.swapins_total),
                swapouts: delta(now.swapouts_total, prev.swapouts_total),
            };
        }
        let gpu_mem_bytes = self
            .gpu
            .as_ref()
            .and_then(|g| g.in_use_bytes)
            .unwrap_or(0);
        self.history_gpu_mem.push(gpu_mem_bytes as f32 / 1_073_741_824.0);
        if self.history_gpu_mem.len() > 240 {
            let n = self.history_gpu_mem.len() - 240;
            self.history_gpu_mem.drain(..n);
        }
        self.battery = battery_info();
        for n in self.system.networks() {
            let entry = self
                .history_net
                .entry(n.name.clone())
                .or_insert_with(|| (Vec::new(), Vec::new()));
            entry.0.push(n.rx_per_sec as f32);
            entry.1.push(n.tx_per_sec as f32);
            if entry.0.len() > 64 {
                let drop_n = entry.0.len() - 64;
                entry.0.drain(..drop_n);
                entry.1.drain(..drop_n);
            }
        }
        for d in self.system.disks() {
            let entry = self
                .history_disk
                .entry(d.mount.clone())
                .or_insert_with(|| (Vec::new(), Vec::new()));
            entry.0.push(d.read_bytes_per_sec as f32);
            entry.1.push(d.write_bytes_per_sec as f32);
            if entry.0.len() > 64 {
                let drop_n = entry.0.len() - 64;
                entry.0.drain(..drop_n);
                entry.1.drain(..drop_n);
            }
        }
        let gpu_pct = self
            .gpu
            .as_ref()
            .and_then(|g| g.device_util)
            .unwrap_or(0.0);
        self.history_gpu.push(gpu_pct);
        let cap = 240;
        if self.history_gpu.len() > cap {
            let n = self.history_gpu.len() - cap;
            self.history_gpu.drain(..n);
        }
        if self.history_cpu.len() > cap {
            let n = self.history_cpu.len() - cap;
            self.history_cpu.drain(..n);
        }
        if self.history_mem.len() > cap {
            let n = self.history_mem.len() - cap;
            self.history_mem.drain(..n);
        }
        self.last_refresh = Instant::now();
        self.check_alerts();
    }

    fn check_alerts(&mut self) {
        let cpu = self.system.global_cpu();
        let hottest = self
            .temps
            .iter()
            .max_by(|a, b| {
                a.celsius
                    .partial_cmp(&b.celsius)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .cloned();
        let cpu_hot = cpu >= self.alert_cpu;
        let temp_hot = hottest
            .as_ref()
            .map(|h| h.celsius >= self.alert_temp)
            .unwrap_or(false);
        let now_active = cpu_hot || temp_hot;
        let cooldown_ok = self
            .last_notified
            .map(|t| t.elapsed() > Duration::from_secs(60))
            .unwrap_or(true);
        if now_active && (!self.alert_active || cooldown_ok) {
            let mut body = Vec::new();
            if cpu_hot {
                body.push(format!("CPU {cpu:.0}% ≥ {:.0}%", self.alert_cpu));
            }
            if let Some(h) = &hottest
                && h.celsius >= self.alert_temp {
                    body.push(format!(
                        "{} {:.1}°C ≥ {:.0}°C",
                        h.label, h.celsius, self.alert_temp
                    ));
                }
            if self.notifications {
                crate::notify::notify("Threshold crossed", &body.join(" · "));
            }
            self.last_notified = Some(Instant::now());
        }
        self.alert_active = now_active;
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status_message = Some((msg.into(), Instant::now()));
    }

    pub fn status(&self) -> Option<&str> {
        match &self.status_message {
            Some((m, t)) if t.elapsed() < Duration::from_secs(4) => Some(m.as_str()),
            _ => None,
        }
    }
}

pub fn run(opts: AppOptions) -> Result<()> {
    enable_raw_mode()?;
    let mut out = stdout();
    execute!(out, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(out);
    let mut terminal = Terminal::new(backend)?;

    // Optional: spawn `caffeinate -di -w <our_pid>` so the Mac stays awake while we run.
    // The `-w` flag makes caffeinate exit when our PID exits, so this is self-cleaning
    // even on hard kills. We keep the Child handle alive for the duration of `run`.
    let _caffeinate = if opts.keep_awake {
        std::process::Command::new("caffeinate")
            .args(["-di", "-w", &std::process::id().to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()
    } else {
        None
    };

    let mut app = App::new(opts);

    let result = event_loop(&mut terminal, &mut app);

    // Save persisted state regardless of how we exit.
    let persisted = PersistedState {
        last_tab: Some(app.tab.key().to_string()),
        process_sort: Some(app.process_sort.key().to_string()),
        process_filter: Some(app.process_filter.clone()),
        alert_temp: Some(app.alert_temp),
        alert_cpu: Some(app.alert_cpu),
        pinned_pids: app.pinned_pids.iter().copied().collect(),
    };
    let _ = state::save(&app.state_path, &persisted);

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    result
}

fn event_loop<B: Backend>(terminal: &mut Terminal<B>, app: &mut App) -> Result<()> {
    loop {
        if !app.paused && app.last_refresh.elapsed() >= app.refresh_interval {
            app.refresh();
        }
        terminal.draw(|f| ui::render(f, app))?;

        if event::poll(Duration::from_millis(80))? {
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    if !handle_key(app, k)? {
                        return Ok(());
                    }
                }
                Event::Mouse(m) => handle_mouse(app, m),
                Event::Resize(_, _) => {}
                _ => {}
            }
        }
    }
}

fn handle_key(app: &mut App, ev: KeyEvent) -> Result<bool> {
    if app.filter_input {
        match ev.code {
            KeyCode::Esc | KeyCode::Enter => {
                app.filter_input = false;
            }
            KeyCode::Backspace => {
                app.process_filter.pop();
            }
            KeyCode::Char(c) => {
                app.process_filter.push(c);
            }
            _ => {}
        }
        return Ok(true);
    }

    if let Some(mut state) = app.fan_target_input.clone() {
        match ev.code {
            KeyCode::Esc => {
                app.fan_target_input = None;
                app.set_status("fan target cancelled");
            }
            KeyCode::Enter => {
                let parsed: Result<f32, _> = state.buf.trim().parse();
                app.fan_target_input = None;
                match parsed {
                    Ok(rpm) => {
                        if !(0.0..=20_000.0).contains(&rpm) {
                            app.set_status(format!("rpm out of range: {rpm}"));
                        } else {
                            let clamped = rpm.clamp(state.min, state.max);
                            write_fan_target(app, state.fan_index, clamped);
                        }
                    }
                    Err(_) => {
                        app.set_status(format!("not a number: '{}'", state.buf));
                    }
                }
            }
            KeyCode::Backspace => {
                state.buf.pop();
                app.fan_target_input = Some(state);
            }
            KeyCode::Char(c) if c.is_ascii_digit() || c == '.' => {
                if state.buf.len() < 6 {
                    state.buf.push(c);
                }
                app.fan_target_input = Some(state);
            }
            _ => {}
        }
        return Ok(true);
    }

    if let Some(mut state) = app.renice_input.clone() {
        match ev.code {
            KeyCode::Esc => {
                app.renice_input = None;
                app.set_status("renice cancelled");
            }
            KeyCode::Enter => {
                let parsed: Result<i32, _> = state.buf.trim().parse();
                app.renice_input = None;
                match parsed {
                    Ok(nice) => match app.system.renice(state.pid, nice) {
                        Ok(_) => app.set_status(format!(
                            "renice {} (PID {}) → {}",
                            state.name, state.pid, nice
                        )),
                        Err(e) => app.set_status(format!("renice failed: {e}")),
                    },
                    Err(_) => app.set_status(format!(
                        "renice: invalid number '{}'",
                        state.buf
                    )),
                }
            }
            KeyCode::Backspace => {
                state.buf.pop();
                app.renice_input = Some(state);
            }
            KeyCode::Char(c) if c == '-' || c.is_ascii_digit() => {
                if state.buf.len() < 4 {
                    state.buf.push(c);
                }
                app.renice_input = Some(state);
            }
            _ => {}
        }
        return Ok(true);
    }

    if app.network_overlay.is_some() {
        match ev.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('N') => {
                app.network_overlay = None;
            }
            KeyCode::Up => {
                if let Some(o) = app.network_overlay.as_mut() {
                    if o.scroll > 0 {
                        o.scroll -= 1;
                    }
                }
            }
            KeyCode::Down => {
                if let Some(o) = app.network_overlay.as_mut() {
                    o.scroll = o.scroll.saturating_add(1);
                }
            }
            KeyCode::PageUp => {
                if let Some(o) = app.network_overlay.as_mut() {
                    o.scroll = o.scroll.saturating_sub(10);
                }
            }
            KeyCode::PageDown => {
                if let Some(o) = app.network_overlay.as_mut() {
                    o.scroll = o.scroll.saturating_add(10);
                }
            }
            KeyCode::Home => {
                if let Some(o) = app.network_overlay.as_mut() {
                    o.scroll = 0;
                }
            }
            _ => {}
        }
        return Ok(true);
    }

    if let Some(d) = app.process_detail.as_mut() {
        if d.search_input {
            // Search prompt mode: keys edit the search string in-place.
            match ev.code {
                KeyCode::Esc => {
                    d.search.clear();
                    d.search_input = false;
                    d.scroll = 0;
                }
                KeyCode::Enter => {
                    d.search_input = false;
                    d.scroll = 0;
                }
                KeyCode::Backspace => {
                    d.search.pop();
                    d.scroll = 0;
                }
                KeyCode::Char(c) => {
                    d.search.push(c);
                    d.scroll = 0;
                }
                _ => {}
            }
            return Ok(true);
        }
        match ev.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('i') => {
                app.process_detail = None;
            }
            KeyCode::Char('/') => {
                d.search.clear();
                d.search_input = true;
            }
            KeyCode::Up => {
                if d.scroll > 0 {
                    d.scroll -= 1;
                }
            }
            KeyCode::Down => {
                d.scroll = d.scroll.saturating_add(1);
            }
            KeyCode::PageUp => {
                d.scroll = d.scroll.saturating_sub(10);
            }
            KeyCode::PageDown => {
                d.scroll = d.scroll.saturating_add(10);
            }
            KeyCode::Home => {
                d.scroll = 0;
            }
            _ => {}
        }
        return Ok(true);
    }

    if let Some(action) = app.pending_action.clone() {
        match ev.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                app.pending_action = None;
                let result = match action.kind {
                    ActionKind::Term => app.system.kill_process(action.pid, false),
                    ActionKind::Kill => app.system.kill_process(action.pid, true),
                    ActionKind::Suspend => app.system.suspend_process(action.pid),
                    ActionKind::Continue => app.system.continue_process(action.pid),
                };
                match result {
                    Ok(_) => app.set_status(format!(
                        "{} → {} (PID {})",
                        action.kind.label(),
                        action.name,
                        action.pid
                    )),
                    Err(e) => app.set_status(format!("{} failed: {e}", action.kind.label())),
                }
            }
            _ => {
                app.pending_action = None;
                app.set_status("cancelled");
            }
        }
        return Ok(true);
    }

    if app.show_help {
        match ev.code {
            KeyCode::Char('?') | KeyCode::Esc | KeyCode::Char('q') => app.show_help = false,
            _ => app.show_help = false,
        }
        return Ok(true);
    }

    match ev.code {
        KeyCode::Char('q') | KeyCode::Char('Q') => return Ok(false),
        KeyCode::Char('c') if ev.modifiers.contains(KeyModifiers::CONTROL) => return Ok(false),
        KeyCode::Tab => {
            app.tab = next_tab(app.tab);
            if app.tab == Tab::Processes {
                app.system.refresh();
            }
        }
        KeyCode::BackTab => {
            app.tab = prev_tab(app.tab);
            if app.tab == Tab::Processes {
                app.system.refresh();
            }
        }
        KeyCode::Char('1') => app.tab = Tab::Overview,
        KeyCode::Char('2') => app.tab = Tab::Fans,
        KeyCode::Char('3') => app.tab = Tab::Cpu,
        KeyCode::Char('4') => app.tab = Tab::Memory,
        KeyCode::Char('5') => app.tab = Tab::Disk,
        KeyCode::Char('6') => {
            app.tab = Tab::Processes;
            app.system.refresh();
        }
        KeyCode::Char('7') => app.tab = Tab::Temps,
        KeyCode::Char('8') => app.tab = Tab::Power,
        KeyCode::Char('p') => {
            app.paused = !app.paused;
            let msg = if app.paused { "paused" } else { "resumed" };
            app.set_status(msg);
        }
        KeyCode::Char('r') => {
            app.refresh();
            app.set_status("refreshed");
        }
        KeyCode::Char('R') if app.tab == Tab::Power => {
            app.gpu_mem_peak = app
                .gpu
                .as_ref()
                .and_then(|g| g.in_use_bytes)
                .unwrap_or(0);
            app.set_status("GPU memory peak reset");
        }
        KeyCode::Char('e') => match export_snapshot(app) {
            Ok(path) => app.set_status(format!("exported snapshot → {}", path.display())),
            Err(e) => app.set_status(format!("export failed: {e}")),
        },
        KeyCode::Char('?') | KeyCode::F(1) => app.show_help = true,
        KeyCode::Up => on_up(app),
        KeyCode::Down => on_down(app),
        KeyCode::Home => on_home(app),
        KeyCode::End => on_end(app),
        KeyCode::PageUp => {
            for _ in 0..10 {
                on_up(app);
            }
        }
        KeyCode::PageDown => {
            for _ in 0..10 {
                on_down(app);
            }
        }
        KeyCode::Char('s') if app.tab == Tab::Processes => {
            app.process_sort = app.process_sort.next();
            app.set_status(format!("sort: {}", app.process_sort.label()));
        }
        KeyCode::Char('t') if app.tab == Tab::Processes => {
            app.process_tree = !app.process_tree;
            app.set_status(if app.process_tree {
                "tree view"
            } else {
                "flat view"
            });
        }
        KeyCode::Char('/') if app.tab == Tab::Processes => {
            app.filter_input = true;
            app.process_filter.clear();
        }
        KeyCode::Char('k') if app.tab == Tab::Processes => stage_action(app, ActionKind::Term),
        KeyCode::Char('K') if app.tab == Tab::Processes => stage_action(app, ActionKind::Kill),
        KeyCode::Char('z') if app.tab == Tab::Processes => stage_action(app, ActionKind::Suspend),
        KeyCode::Char('c') if app.tab == Tab::Processes => stage_action(app, ActionKind::Continue),
        KeyCode::Char('n') if app.tab == Tab::Processes => stage_renice(app),
        KeyCode::Char('i') if app.tab == Tab::Processes => open_process_detail(app),
        KeyCode::Char(' ') if app.tab == Tab::Processes => toggle_pin_selected(app),
        KeyCode::Char('N') if app.tab == Tab::Disk => open_network_overlay(app),
        KeyCode::Char('E') if app.tab == Tab::Processes => match export_processes_csv(app) {
            Ok(path) => app.set_status(format!("exported processes CSV → {}", path.display())),
            Err(e) => app.set_status(format!("CSV export failed: {e}")),
        },
        KeyCode::Char('a') if app.tab == Tab::Fans => set_fan_mode(app, 0),
        KeyCode::Char('f') if app.tab == Tab::Fans => set_fan_mode(app, 1),
        KeyCode::Char('m') if app.tab == Tab::Fans => set_fan_max(app),
        KeyCode::Char('n') if app.tab == Tab::Fans => set_fan_min(app),
        KeyCode::Char('+') | KeyCode::Char('=') if app.tab == Tab::Fans => adjust_fan(app, 100.0),
        KeyCode::Char('-') | KeyCode::Char('_') if app.tab == Tab::Fans => adjust_fan(app, -100.0),
        KeyCode::Char(']') if app.tab == Tab::Fans => adjust_fan(app, 500.0),
        KeyCode::Char('[') if app.tab == Tab::Fans => adjust_fan(app, -500.0),
        KeyCode::Char('s') if app.tab == Tab::Fans => open_fan_target_input(app),
        KeyCode::Char('C') if app.tab == Tab::Fans => match capture_curve_point(app) {
            Ok((t, rpm)) => app.set_status(format!(
                "captured live curve point: {t:.1}°C → {rpm:.0} rpm"
            )),
            Err(e) => app.set_status(format!("capture failed: {e}")),
        },
        _ => {}
    }
    Ok(true)
}

fn handle_mouse(app: &mut App, m: MouseEvent) {
    match m.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            // The tab bar lives on rows 0..3 of the frame; row 1 holds the labels.
            if m.row <= 2 {
                if let Ok((cols, _)) = crossterm::terminal::size()
                    && cols > 0 {
                        let tabs = Tab::all();
                        let idx = ((m.column as usize) * tabs.len() / cols as usize)
                            .min(tabs.len() - 1);
                        app.tab = tabs[idx];
                        if app.tab == Tab::Processes {
                            app.system.refresh();
                        }
                    }
            } else if app.tab == Tab::Processes {
                // Process table starts after the 3-row tab bar; row 4 (offset 0
                // within the table block) is the column header, so the first
                // data row is row 5 in screen coords. The detail footer steals
                // the bottom 5 rows, and the status bar another 1.
                if let Ok((_, rows)) = crossterm::terminal::size() {
                    let table_top = 4u16; // tab bar (3) + header (1)
                    let table_bottom = rows.saturating_sub(6); // detail (5) + status (1)
                    if m.row >= table_top && m.row < table_bottom {
                        let visible_offset = (m.row - table_top) as usize;
                        let idx = app.process_scroll + visible_offset;
                        let total = app.filtered_processes().len();
                        if total > 0 {
                            app.process_selected = idx.min(total - 1);
                            update_selected_pid(app);
                        }
                    }
                }
            } else if app.tab == Tab::Fans {
                // Fan rows live just under the tab bar + 1-row header.
                if !app.fans.is_empty() {
                    let table_top = 5u16;
                    if m.row >= table_top {
                        let idx = (m.row - table_top) as usize;
                        app.fan_selected = idx.min(app.fans.len() - 1);
                    }
                }
            }
        }
        MouseEventKind::ScrollDown if app.tab == Tab::Processes => {
            for _ in 0..3 {
                app.process_selected = app.process_selected.saturating_add(1);
            }
            update_selected_pid(app);
        }
        MouseEventKind::ScrollUp if app.tab == Tab::Processes => {
            for _ in 0..3 {
                if app.process_selected > 0 {
                    app.process_selected -= 1;
                }
            }
            update_selected_pid(app);
        }
        _ => {}
    }
}

fn next_tab(t: Tab) -> Tab {
    let all = Tab::all();
    let idx = all.iter().position(|&x| x == t).unwrap_or(0);
    all[(idx + 1) % all.len()]
}

fn prev_tab(t: Tab) -> Tab {
    let all = Tab::all();
    let idx = all.iter().position(|&x| x == t).unwrap_or(0);
    all[(idx + all.len() - 1) % all.len()]
}

fn on_up(app: &mut App) {
    match app.tab {
        Tab::Processes => {
            if app.process_selected > 0 {
                app.process_selected -= 1;
            }
            update_selected_pid(app);
        }
        Tab::Fans => {
            if app.fan_selected > 0 {
                app.fan_selected -= 1;
            }
        }
        _ => {}
    }
}

fn on_down(app: &mut App) {
    match app.tab {
        Tab::Processes => {
            app.process_selected = app.process_selected.saturating_add(1);
            update_selected_pid(app);
        }
        Tab::Fans => {
            if !app.fans.is_empty() {
                app.fan_selected = (app.fan_selected + 1).min(app.fans.len() - 1);
            }
        }
        _ => {}
    }
}

/// After a navigation key changes `process_selected`, remember which PID
/// occupies that slot so we can keep tracking the same process even when the
/// sort order or filter changes between refreshes.
fn update_selected_pid(app: &mut App) {
    let list = app.filtered_processes();
    if list.is_empty() {
        app.process_selected_pid = None;
        return;
    }
    let idx = app.process_selected.min(list.len() - 1);
    app.process_selected_pid = Some(list[idx].pid);
}

/// Inverse: if the pinned PID still exists, snap the selected index to its
/// current row. Called once per frame so the cursor follows the process even
/// when its position shifts due to changing CPU usage / new arrivals.
pub fn reconcile_selected_pid(
    app: &mut App,
    list: &[(crate::system::ProcessRow, usize)],
) {
    if list.is_empty() {
        return;
    }
    if let Some(pid) = app.process_selected_pid {
        if let Some(pos) = list.iter().position(|(p, _)| p.pid == pid) {
            app.process_selected = pos;
            return;
        }
        // PID is gone — fall back to clamping the old index.
        app.process_selected_pid = None;
    }
    let max = list.len() - 1;
    if app.process_selected > max {
        app.process_selected = max;
    }
}

fn on_home(app: &mut App) {
    match app.tab {
        Tab::Processes => app.process_selected = 0,
        Tab::Fans => app.fan_selected = 0,
        _ => {}
    }
}

fn on_end(app: &mut App) {
    if let Tab::Fans = app.tab
        && !app.fans.is_empty() {
            app.fan_selected = app.fans.len() - 1;
        }
}

fn open_network_overlay(app: &mut App) {
    let (lines, error) = match std::process::Command::new("lsof")
        .args(["-iTCP", "-iUDP", "-P", "-nP", "+c", "0"])
        .output()
    {
        Ok(out) if out.status.success() || !out.stdout.is_empty() => (
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(|l| l.to_string())
                .collect::<Vec<_>>(),
            None,
        ),
        Ok(out) => (
            Vec::new(),
            Some(format!(
                "lsof exit {:?}: {}",
                out.status.code(),
                String::from_utf8_lossy(&out.stderr).trim()
            )),
        ),
        Err(e) => (Vec::new(), Some(format!("spawn lsof: {e}"))),
    };
    app.network_overlay = Some(NetworkOverlay {
        lines,
        scroll: 0,
        error,
    });
}

fn export_processes_csv(app: &App) -> anyhow::Result<std::path::PathBuf> {
    use std::io::Write;
    let list = app.filtered_processes();
    let dir = dirs::home_dir()
        .ok_or_else(|| anyhow::anyhow!("HOME not set"))?
        .join(".config")
        .join("mac_fan_mpc")
        .join("snapshots");
    std::fs::create_dir_all(&dir)?;
    let ts = chrono::Local::now().format("%Y%m%dT%H%M%S");
    let path = dir.join(format!("processes_{ts}.csv"));
    let mut f = std::fs::File::create(&path)?;
    writeln!(
        f,
        "pid,ppid,user,state,cpu_pct,memory_bytes,read_bytes_per_sec,write_bytes_per_sec,name,cmd"
    )?;
    for p in &list {
        // Quote and escape any commas / quotes in name and cmd.
        let q = |s: &str| -> String {
            if s.contains(',') || s.contains('"') || s.contains('\n') {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.to_string()
            }
        };
        writeln!(
            f,
            "{},{},{},{},{:.2},{},{},{},{},{}",
            p.pid,
            p.ppid,
            q(&p.user.clone().unwrap_or_default()),
            q(&p.status),
            p.cpu,
            p.memory,
            p.disk_read,
            p.disk_write,
            q(&p.name),
            q(&p.cmd),
        )?;
    }
    Ok(path)
}

fn open_fan_target_input(app: &mut App) {
    if app.fans.is_empty() {
        app.set_status("no fans detected");
        return;
    }
    let idx = app.fan_selected.min(app.fans.len() - 1);
    let fan = &app.fans[idx];
    app.fan_target_input = Some(FanTargetState {
        fan_index: fan.index,
        min: fan.min.unwrap_or(0.0),
        max: fan.max.unwrap_or(20_000.0),
        buf: String::new(),
    });
}

fn toggle_pin_selected(app: &mut App) {
    let list = app.filtered_processes();
    if list.is_empty() {
        app.set_status("no process selected");
        return;
    }
    let idx = app.process_selected.min(list.len() - 1);
    let p = &list[idx];
    if app.pinned_pids.remove(&p.pid) {
        app.set_status(format!("unpinned {} (PID {})", p.name, p.pid));
    } else {
        app.pinned_pids.insert(p.pid);
        app.set_status(format!("pinned {} (PID {})", p.name, p.pid));
    }
}

fn open_process_detail(app: &mut App) {
    let list = app.filtered_processes();
    if list.is_empty() {
        app.set_status("no process selected");
        return;
    }
    let idx = app.process_selected.min(list.len() - 1);
    let p = list[idx].clone();
    let summary = vec![
        format!(
            "PID {}  PPID {}  USER {}  STATE {}",
            p.pid,
            p.ppid,
            p.user.clone().unwrap_or_default(),
            p.status
        ),
        format!(
            "CPU {:.1}%   MEM {}   R/s {}   W/s {}",
            p.cpu,
            crate::util::human_bytes(p.memory),
            crate::util::human_rate(p.disk_read),
            crate::util::human_rate(p.disk_write)
        ),
        format!(
            "CMD {}",
            if p.cmd.is_empty() {
                p.name.clone()
            } else {
                p.cmd.clone()
            }
        ),
    ];
    let (lsof_lines, error) = match std::process::Command::new("lsof")
        .args(["-nP", "+c", "0", "-p", &p.pid.to_string()])
        .output()
    {
        Ok(out) if out.status.success() => (
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(|l| l.to_string())
                .collect::<Vec<_>>(),
            None,
        ),
        Ok(out) => (
            Vec::new(),
            Some(format!(
                "lsof exit {:?}: {}",
                out.status.code(),
                String::from_utf8_lossy(&out.stderr).trim()
            )),
        ),
        Err(e) => (Vec::new(), Some(format!("spawn lsof: {e}"))),
    };
    app.process_detail = Some(ProcessDetail {
        pid: p.pid,
        name: p.name.clone(),
        summary,
        lsof_lines,
        scroll: 0,
        error,
        search: String::new(),
        search_input: false,
    });
}

fn capture_curve_point(app: &App) -> anyhow::Result<(f32, f32)> {
    use anyhow::Context;
    let temp = app
        .temps
        .iter()
        .max_by(|a, b| {
            a.celsius
                .partial_cmp(&b.celsius)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|t| t.celsius)
        .ok_or_else(|| anyhow::anyhow!("no temperature sensors available"))?;
    let fan = app
        .fans
        .get(app.fan_selected)
        .ok_or_else(|| anyhow::anyhow!("no fan selected"))?;
    let rpm = fan
        .actual
        .ok_or_else(|| anyhow::anyhow!("fan F{} has no actual RPM", fan.index))?;
    let path = crate::autofan::default_config_path();
    let mut file = if path.exists() {
        let body = std::fs::read_to_string(&path)
            .with_context(|| format!("read {}", path.display()))?;
        serde_json::from_str::<crate::autofan::PresetFile>(&body)
            .unwrap_or_else(|_| crate::autofan::PresetFile {
                curves: std::collections::BTreeMap::new(),
            })
    } else {
        crate::autofan::PresetFile {
            curves: std::collections::BTreeMap::new(),
        }
    };
    let preset = file
        .curves
        .entry("live".to_string())
        .or_insert_with(|| crate::autofan::Preset {
            points: Vec::new(),
            interval: Some(2),
            smoothing: Some(0.4),
            description: Some("captured from TUI via 'C'".into()),
        });
    // Replace any existing point within 1°C of the captured temp to avoid clusters.
    preset.points.retain(|(t, _)| (t - temp).abs() > 1.0);
    preset.points.push((temp, rpm));
    preset
        .points
        .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create {}", parent.display()))?;
    }
    let body = serde_json::to_string_pretty(&file)?;
    std::fs::write(&path, body).with_context(|| format!("write {}", path.display()))?;
    Ok((temp, rpm))
}

fn export_snapshot(app: &App) -> anyhow::Result<std::path::PathBuf> {
    let s = &app.system;
    let (l1, l5, l15) = s.load_average();
    let mut top = app.system.processes();
    top.sort_by(|a, b| {
        b.cpu
            .partial_cmp(&a.cpu)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let top_json: Vec<_> = top
        .into_iter()
        .take(50)
        .map(|p| {
            serde_json::json!({
                "pid": p.pid,
                "ppid": p.ppid,
                "name": p.name,
                "cpu_pct": p.cpu,
                "memory_bytes": p.memory,
                "read_bytes_per_sec": p.disk_read,
                "write_bytes_per_sec": p.disk_write,
                "status": p.status,
                "user": p.user,
            })
        })
        .collect();
    let body = serde_json::json!({
        "captured_at": chrono::Local::now().to_rfc3339(),
        "host": {
            "name": s.host_name,
            "os": format!("{} {}", s.os_name.clone().unwrap_or_default(), s.os_version.clone().unwrap_or_default()),
            "kernel": s.kernel_version,
            "uptime_secs": s.uptime_secs(),
            "load_average": [l1, l5, l15],
            "process_count": s.process_count(),
        },
        "cpu": {
            "brand": s.cpu_brand,
            "logical_cores": s.logical_core_count,
            "physical_cores": s.physical_core_count,
            "global_usage_pct": s.global_cpu(),
            "per_core_pct": s.per_cpu(),
            "per_core_mhz": s.cpu_freqs_mhz(),
        },
        "memory": {
            "total": s.memory_total(),
            "used": s.memory_used(),
            "available": s.memory_available(),
            "free": s.memory_free(),
            "used_pct": s.memory_used_pct(),
            "swap_total": s.swap_total(),
            "swap_used": s.swap_used(),
            "swap_used_pct": s.swap_used_pct(),
            "wired_bytes": app.vm_stats.as_ref().map(|v| v.wired_bytes()),
            "compressed_bytes": app.vm_stats.as_ref().map(|v| v.compressed_bytes()),
        },
        "gpu": app.gpu.as_ref().map(|g| serde_json::json!({
            "device_util_pct": g.device_util,
            "renderer_util_pct": g.renderer_util,
            "tiler_util_pct": g.tiler_util,
            "in_use_bytes": g.in_use_bytes,
            "allocated_bytes": g.allocated_bytes,
            "session_peak_bytes": app.gpu_mem_peak,
        })),
        "fans": app.fans.iter().map(|f| serde_json::json!({
            "index": f.index,
            "actual_rpm": f.actual,
            "target_rpm": f.target,
            "min_rpm": f.min,
            "max_rpm": f.max,
            "mode": f.mode,
        })).collect::<Vec<_>>(),
        "temperatures": app.temps.iter().map(|t| serde_json::json!({
            "key": t.key,
            "label": t.label,
            "celsius": t.celsius,
        })).collect::<Vec<_>>(),
        "power": {
            "system_watts": app.power.system_watts,
            "cpu_watts": app.power.cpu_watts,
            "gpu_watts": app.power.gpu_watts,
        },
        "battery": app.battery.as_ref().map(|b| serde_json::json!({
            "charge_pct": b.charge_pct,
            "state": b.state,
            "time_remaining": b.time_remaining,
            "cycle_count": b.cycle_count,
            "source": b.source,
            "current_capacity_mah": b.current_capacity_mah,
            "max_capacity_mah": b.max_capacity_mah,
            "design_capacity_mah": b.design_capacity_mah,
            "health_ratio": b.health_ratio,
        })),
        "top_processes": top_json,
    });
    let dir = dirs::home_dir()
        .ok_or_else(|| anyhow::anyhow!("HOME not set"))?
        .join(".config")
        .join("mac_fan_mpc")
        .join("snapshots");
    std::fs::create_dir_all(&dir)?;
    let ts = chrono::Local::now().format("%Y%m%dT%H%M%S");
    let path = dir.join(format!("snapshot_{ts}.json"));
    std::fs::write(&path, serde_json::to_string_pretty(&body)?)?;
    Ok(path)
}

fn stage_renice(app: &mut App) {
    let list = app.filtered_processes();
    if list.is_empty() {
        app.set_status("no process selected");
        return;
    }
    let idx = app.process_selected.min(list.len() - 1);
    let p = &list[idx];
    app.renice_input = Some(ReniceState {
        pid: p.pid,
        name: p.name.clone(),
        buf: String::new(),
    });
}

fn stage_action(app: &mut App, kind: ActionKind) {
    let list = app.filtered_processes();
    if list.is_empty() {
        app.set_status("no process selected");
        return;
    }
    let idx = app.process_selected.min(list.len() - 1);
    let p = &list[idx];
    app.pending_action = Some(PendingAction {
        pid: p.pid,
        name: p.name.clone(),
        kind,
    });
}

fn set_fan_mode(app: &mut App, mode: u8) {
    if let Some(idx) = current_fan(app)
        && let Some(smc) = &app.smc {
            match smc.write_u8(&format!("F{idx}Md"), mode) {
                Ok(_) => app.set_status(format!(
                    "fan {idx} mode set to {}",
                    if mode == 0 { "auto" } else { "forced" }
                )),
                Err(e) => app.set_status(format!("fan {idx} mode write failed: {e}")),
            }
        }
}

fn set_fan_max(app: &mut App) {
    if let Some(idx) = current_fan(app) {
        let max = app.fans[app.fan_selected].max.unwrap_or(6000.0);
        write_fan_target(app, idx, max);
    }
}

fn set_fan_min(app: &mut App) {
    if let Some(idx) = current_fan(app) {
        let min = app.fans[app.fan_selected].min.unwrap_or(1000.0);
        write_fan_target(app, idx, min);
    }
}

fn adjust_fan(app: &mut App, delta: f32) {
    if let Some(idx) = current_fan(app) {
        let cur = app.fans[app.fan_selected]
            .target
            .or(app.fans[app.fan_selected].actual)
            .unwrap_or(2000.0);
        let new = (cur + delta).max(0.0);
        write_fan_target(app, idx, new);
    }
}

fn current_fan(app: &App) -> Option<u8> {
    app.fans.get(app.fan_selected).map(|f| f.index)
}

fn write_fan_target(app: &mut App, idx: u8, rpm: f32) {
    if let Some(smc) = &app.smc {
        if let Err(e) = smc.write_u8(&format!("F{idx}Md"), 1) {
            app.set_status(format!("fan {idx} forced-mode write failed: {e}"));
            return;
        }
        match smc.write_numeric(&format!("F{idx}Tg"), rpm) {
            Ok(_) => app.set_status(format!("fan {idx} target -> {rpm:.0} rpm")),
            Err(e) => app.set_status(format!("fan {idx} target write failed: {e}")),
        }
    }
}

impl App {
    pub fn filtered_processes(&self) -> Vec<crate::system::ProcessRow> {
        self.process_rows().into_iter().map(|(p, _)| p).collect()
    }

    /// Returns (process, indent depth) tuples. Depth is 0 in flat view; in tree
    /// view, children are listed under their parents with increasing depth.
    pub fn process_rows(&self) -> Vec<(crate::system::ProcessRow, usize)> {
        let mut list = self.system.processes();
        if !self.process_filter.is_empty() {
            let needle = self.process_filter.to_lowercase();
            list.retain(|p| {
                p.name.to_lowercase().contains(&needle)
                    || p.cmd.to_lowercase().contains(&needle)
                    || p.pid.to_string() == needle
            });
        }
        let sort = self.process_sort;
        let cmp = move |a: &crate::system::ProcessRow,
                        b: &crate::system::ProcessRow|
              -> std::cmp::Ordering {
            match sort {
                ProcessSort::Cpu => b
                    .cpu
                    .partial_cmp(&a.cpu)
                    .unwrap_or(std::cmp::Ordering::Equal),
                ProcessSort::Memory => b.memory.cmp(&a.memory),
                ProcessSort::Pid => a.pid.cmp(&b.pid),
                ProcessSort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                ProcessSort::DiskRead => b.disk_read.cmp(&a.disk_read),
                ProcessSort::DiskWrite => b.disk_write.cmp(&a.disk_write),
            }
        };
        list.sort_by(cmp);

        if !self.process_tree {
            // Move pinned PIDs to the front of the list (keeping their relative
            // order). In tree mode pinning is ignored — the parent chain wins.
            if !self.pinned_pids.is_empty() {
                let (pinned, rest): (Vec<_>, Vec<_>) =
                    list.into_iter().partition(|p| self.pinned_pids.contains(&p.pid));
                return pinned
                    .into_iter()
                    .chain(rest)
                    .map(|p| (p, 0usize))
                    .collect();
            }
            return list.into_iter().map(|p| (p, 0usize)).collect();
        }

        use std::collections::{HashMap, HashSet};
        let pids: HashSet<u32> = list.iter().map(|p| p.pid).collect();
        let by_pid: HashMap<u32, crate::system::ProcessRow> =
            list.iter().cloned().map(|p| (p.pid, p)).collect();
        let mut children_of: HashMap<u32, Vec<u32>> = HashMap::new();
        for p in &list {
            children_of.entry(p.ppid).or_default().push(p.pid);
        }
        // A root is any process whose parent isn't in the filtered set.
        let mut roots: Vec<u32> = list
            .iter()
            .filter(|p| !pids.contains(&p.ppid) || p.ppid == p.pid)
            .map(|p| p.pid)
            .collect();
        roots.sort_by(|a, b| cmp(&by_pid[a], &by_pid[b]));

        let mut out: Vec<(crate::system::ProcessRow, usize)> = Vec::with_capacity(list.len());
        let mut visited: HashSet<u32> = HashSet::new();
        for r in roots {
            push_tree(r, 0, &by_pid, &children_of, &mut visited, &mut out, &cmp);
        }
        for p in &list {
            if !visited.contains(&p.pid) {
                out.push((p.clone(), 0));
            }
        }
        out
    }
}

fn push_tree<F>(
    pid: u32,
    depth: usize,
    by_pid: &std::collections::HashMap<u32, crate::system::ProcessRow>,
    children_of: &std::collections::HashMap<u32, Vec<u32>>,
    visited: &mut std::collections::HashSet<u32>,
    out: &mut Vec<(crate::system::ProcessRow, usize)>,
    cmp: &F,
) where
    F: Fn(&crate::system::ProcessRow, &crate::system::ProcessRow) -> std::cmp::Ordering,
{
    if !visited.insert(pid) {
        return;
    }
    let Some(row) = by_pid.get(&pid) else { return };
    out.push((row.clone(), depth));
    if let Some(kids) = children_of.get(&pid) {
        let mut kids = kids.clone();
        kids.sort_by(|a, b| cmp(&by_pid[a], &by_pid[b]));
        for k in kids {
            push_tree(k, depth + 1, by_pid, children_of, visited, out, cmp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    fn row(pid: u32, ppid: u32, name: &str, cpu: f32) -> crate::system::ProcessRow {
        crate::system::ProcessRow {
            pid,
            ppid,
            name: name.into(),
            cmd: String::new(),
            cpu,
            memory: 0,
            disk_read: 0,
            disk_write: 0,
            user: None,
            status: String::new(),
        }
    }

    #[test]
    fn push_tree_dfs_orders_children_under_parents() {
        // launchd (1)
        //   ├── shell (10)  cpu 20
        //   │     └── editor (11)  cpu 5
        //   └── browser (20)  cpu 50
        let by_pid: HashMap<u32, crate::system::ProcessRow> = [
            row(1, 0, "launchd", 0.0),
            row(10, 1, "shell", 20.0),
            row(11, 10, "editor", 5.0),
            row(20, 1, "browser", 50.0),
        ]
        .into_iter()
        .map(|p| (p.pid, p))
        .collect();
        let mut children_of: HashMap<u32, Vec<u32>> = HashMap::new();
        children_of.insert(0, vec![1]);
        children_of.insert(1, vec![10, 20]);
        children_of.insert(10, vec![11]);

        let cmp = |a: &crate::system::ProcessRow, b: &crate::system::ProcessRow| {
            b.cpu
                .partial_cmp(&a.cpu)
                .unwrap_or(std::cmp::Ordering::Equal)
        };
        let mut visited = HashSet::new();
        let mut out: Vec<(crate::system::ProcessRow, usize)> = Vec::new();
        push_tree(1, 0, &by_pid, &children_of, &mut visited, &mut out, &cmp);

        let names: Vec<(&str, usize)> = out.iter().map(|(p, d)| (p.name.as_str(), *d)).collect();
        assert_eq!(
            names,
            vec![
                ("launchd", 0),
                ("browser", 1), // higher cpu before shell
                ("shell", 1),
                ("editor", 2),
            ]
        );
    }

    #[test]
    fn push_tree_handles_cycles_without_looping() {
        // 10 → 20 → 10 cycle
        let by_pid: HashMap<u32, crate::system::ProcessRow> = [
            row(10, 20, "a", 1.0),
            row(20, 10, "b", 1.0),
        ]
        .into_iter()
        .map(|p| (p.pid, p))
        .collect();
        let mut children_of: HashMap<u32, Vec<u32>> = HashMap::new();
        children_of.insert(20, vec![10]);
        children_of.insert(10, vec![20]);
        let cmp = |a: &crate::system::ProcessRow, b: &crate::system::ProcessRow| a.pid.cmp(&b.pid);
        let mut visited = HashSet::new();
        let mut out: Vec<(crate::system::ProcessRow, usize)> = Vec::new();
        push_tree(10, 0, &by_pid, &children_of, &mut visited, &mut out, &cmp);
        // Each pid appears at most once even with the cycle.
        assert_eq!(out.len(), 2);
        let pids: HashSet<u32> = out.iter().map(|(p, _)| p.pid).collect();
        assert_eq!(pids, [10, 20].into_iter().collect());
    }

    #[test]
    fn action_kind_destructive_flag() {
        assert!(ActionKind::Term.destructive());
        assert!(ActionKind::Kill.destructive());
        assert!(!ActionKind::Suspend.destructive());
        assert!(!ActionKind::Continue.destructive());
    }

    #[test]
    fn tab_key_roundtrip() {
        for t in Tab::all() {
            let k = t.key();
            assert_eq!(
                Tab::from_key(k),
                Some(*t),
                "tab '{k}' should round-trip through key()/from_key()"
            );
        }
    }

    #[test]
    fn tab_from_key_unknown_returns_none() {
        assert!(Tab::from_key("not-a-tab").is_none());
        assert!(Tab::from_key("").is_none());
    }

    #[test]
    fn tab_titles_are_all_distinct() {
        use std::collections::HashSet;
        let titles: HashSet<&str> = Tab::all().iter().map(|t| t.title()).collect();
        assert_eq!(titles.len(), Tab::all().len(), "tab titles must be unique");
    }

    #[test]
    fn process_sort_key_roundtrip() {
        let all = [
            ProcessSort::Cpu,
            ProcessSort::Memory,
            ProcessSort::Pid,
            ProcessSort::Name,
            ProcessSort::DiskRead,
            ProcessSort::DiskWrite,
        ];
        for sort in all {
            let k = sort.key();
            assert_eq!(
                ProcessSort::from_key(k),
                Some(sort),
                "sort '{k}' should round-trip"
            );
        }
    }

    #[test]
    fn process_sort_next_cycles_through_all_variants() {
        let mut sort = ProcessSort::Cpu;
        let mut seen = std::collections::HashSet::new();
        for _ in 0..6 {
            seen.insert(sort.key());
            sort = sort.next();
        }
        assert_eq!(seen.len(), 6, "next() should visit all 6 sort variants");
        // After 6 next() calls we should be back at the start.
        assert_eq!(sort, ProcessSort::Cpu);
    }
}
