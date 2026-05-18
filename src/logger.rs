use anyhow::Result;
use std::fs::OpenOptions;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::smc::Smc;
use crate::system::SystemSnapshot;

pub struct Config {
    pub interval_secs: u64,
    pub count: u64,
    pub json: bool,
    pub out_path: Option<PathBuf>,
}

pub fn run(cfg: Config) -> Result<()> {
    let interval = Duration::from_secs(cfg.interval_secs.max(1));
    let smc = Smc::open().ok();
    let mut sys = SystemSnapshot::new();
    sys.refresh();
    // First sample after one tick so CPU deltas are populated.
    std::thread::sleep(Duration::from_millis(1000));

    let mut out: Box<dyn Write> = if let Some(p) = &cfg.out_path {
        Box::new(BufWriter::new(
            OpenOptions::new().create(true).append(true).open(p)?,
        ))
    } else {
        Box::new(BufWriter::new(std::io::stdout().lock()))
    };

    if !cfg.json {
        // CSV header
        writeln!(
            out,
            "timestamp,cpu_pct,mem_pct,swap_pct,gpu_pct,sys_watts,max_temp_c,max_temp_key,fan0_rpm,fan1_rpm,fan2_rpm,fan3_rpm"
        )?;
    }

    let mut i: u64 = 0;
    loop {
        if cfg.count != 0 && i >= cfg.count {
            break;
        }
        let started = Instant::now();
        sys.refresh();
        let (fans, hottest, power_w) = if let Some(smc) = &smc {
            let fans = smc.fans().unwrap_or_default();
            let temps = smc.temperatures();
            let hottest = temps.into_iter().max_by(|a, b| {
                a.celsius
                    .partial_cmp(&b.celsius)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let power = smc.power().system_watts;
            (fans, hottest, power)
        } else {
            (Vec::new(), None, None)
        };
        let gpu = sys.gpu_stats().and_then(|g| g.device_util);
        let ts = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f%z");

        if cfg.json {
            let obj = serde_json::json!({
                "timestamp": ts.to_string(),
                "cpu_pct": sys.global_cpu(),
                "mem_pct": sys.memory_used_pct(),
                "swap_pct": sys.swap_used_pct(),
                "gpu_pct": gpu,
                "sys_watts": power_w,
                "hottest_temp": hottest.as_ref().map(|h| serde_json::json!({
                    "key": h.key,
                    "label": h.label,
                    "celsius": h.celsius,
                })),
                "fans": fans.iter().map(|f| serde_json::json!({
                    "index": f.index,
                    "rpm": f.actual,
                    "target": f.target,
                    "mode": f.mode,
                })).collect::<Vec<_>>(),
            });
            writeln!(out, "{}", serde_json::to_string(&obj)?)?;
        } else {
            let mut rpms = [None; 4];
            for f in &fans {
                if let (Some(r), idx) = (f.actual, f.index as usize)
                    && idx < rpms.len() {
                        rpms[idx] = Some(r);
                    }
            }
            writeln!(
                out,
                "{ts},{cpu:.2},{mem:.2},{swap:.2},{gpu},{watts},{hot_c},{hot_k},{r0},{r1},{r2},{r3}",
                cpu = sys.global_cpu(),
                mem = sys.memory_used_pct(),
                swap = sys.swap_used_pct(),
                gpu = gpu.map(|v| format!("{v:.2}")).unwrap_or_default(),
                watts = power_w.map(|v| format!("{v:.2}")).unwrap_or_default(),
                hot_c = hottest
                    .as_ref()
                    .map(|h| format!("{:.2}", h.celsius))
                    .unwrap_or_default(),
                hot_k = hottest.as_ref().map(|h| h.key.as_str()).unwrap_or(""),
                r0 = rpms[0].map(|v| format!("{v:.0}")).unwrap_or_default(),
                r1 = rpms[1].map(|v| format!("{v:.0}")).unwrap_or_default(),
                r2 = rpms[2].map(|v| format!("{v:.0}")).unwrap_or_default(),
                r3 = rpms[3].map(|v| format!("{v:.0}")).unwrap_or_default(),
            )?;
        }
        out.flush()?;
        i += 1;

        let elapsed = started.elapsed();
        if elapsed < interval {
            std::thread::sleep(interval - elapsed);
        }
    }
    Ok(())
}
