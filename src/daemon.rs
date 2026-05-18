use anyhow::{Context, Result, bail};
use std::path::PathBuf;

pub struct InstallOpts {
    pub preset: String,
    pub system: bool,
    pub label: Option<String>,
    pub print: bool,
}

const DEFAULT_LABEL: &str = "com.user.mac_fan_mpc.autofan";

pub fn plist_path(system: bool, label: &str) -> Result<PathBuf> {
    if system {
        Ok(PathBuf::from(format!("/Library/LaunchDaemons/{label}.plist")))
    } else {
        let home = dirs::home_dir().context("HOME not set")?;
        Ok(home.join("Library/LaunchAgents").join(format!("{label}.plist")))
    }
}

pub fn render_plist(opts: &InstallOpts, bin: &str) -> String {
    let label = opts.label.clone().unwrap_or_else(|| DEFAULT_LABEL.to_string());
    let log_dir = if opts.system {
        "/var/log"
    } else {
        "/tmp"
    };
    // Indent ProgramArguments and the path entries.
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{bin}</string>
        <string>auto-fan</string>
        <string>--preset</string>
        <string>{preset}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>StandardOutPath</key>
    <string>{log_dir}/mac_fan_mpc.out.log</string>
    <key>StandardErrorPath</key>
    <string>{log_dir}/mac_fan_mpc.err.log</string>
</dict>
</plist>
"#,
        label = label,
        bin = bin,
        preset = opts.preset,
        log_dir = log_dir,
    )
}

pub fn install(opts: InstallOpts) -> Result<()> {
    // Resolve absolute path to the running binary so launchd can locate it.
    let bin = std::env::current_exe().context("locate current executable")?;
    let bin = bin
        .canonicalize()
        .unwrap_or(bin)
        .to_string_lossy()
        .into_owned();
    // Validate that the preset exists *before* writing anything to disk.
    let _ = crate::autofan::load_presets(None)
        .context("preset config missing — create ~/.config/mac_fan_mpc/curves.json first")?
        .curves
        .get(&opts.preset)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("preset '{}' not found in curves.json", opts.preset))?;

    let plist = render_plist(&opts, &bin);
    if opts.print {
        print!("{plist}");
        return Ok(());
    }
    let label = opts.label.clone().unwrap_or_else(|| DEFAULT_LABEL.to_string());
    let path = plist_path(opts.system, &label)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create dir {}", parent.display()))?;
    }
    std::fs::write(&path, &plist)
        .with_context(|| format!("write {}", path.display()))?;
    eprintln!("wrote {}", path.display());
    let scope = if opts.system { "system" } else { "gui/$UID" };
    let sudo = if opts.system { "sudo " } else { "" };
    eprintln!();
    eprintln!("to start (and arm at boot):");
    eprintln!("  {sudo}launchctl bootstrap {scope} {}", path.display());
    eprintln!("to stop:");
    eprintln!(
        "  {sudo}launchctl bootout {scope}/{label}"
    );
    eprintln!();
    eprintln!("logs:");
    let log_dir = if opts.system { "/var/log" } else { "/tmp" };
    eprintln!("  {log_dir}/mac_fan_mpc.out.log");
    eprintln!("  {log_dir}/mac_fan_mpc.err.log");
    if opts.system {
        eprintln!();
        eprintln!("note: SMC writes need root, so for fan control you must install as --system.");
    } else {
        eprintln!();
        eprintln!("note: this is a user agent; fan writes will fail without root. Add --system to install as a LaunchDaemon.");
    }
    Ok(())
}

pub fn status(system: bool, label: Option<String>) -> Result<()> {
    let label = label.unwrap_or_else(|| DEFAULT_LABEL.to_string());
    let path = plist_path(system, &label)?;
    if path.exists() {
        println!("plist: {}  (exists)", path.display());
    } else {
        println!("plist: {}  (NOT installed)", path.display());
    }
    let scope = if system {
        "system".to_string()
    } else {
        // For user agents we need the actual UID rather than $UID.
        let uid = unsafe { libc::getuid() };
        format!("gui/{uid}")
    };
    let target = format!("{scope}/{label}");
    println!("launchctl target: {target}");
    println!();
    let out = std::process::Command::new("launchctl")
        .args(["print", &target])
        .output()
        .context("spawn launchctl")?;
    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout);
        // launchctl print is verbose; trim to the most useful subset
        // (state, last exit code, pid). Print everything if we can't find
        // any of the expected markers.
        let mut keep = Vec::new();
        for line in s.lines() {
            let t = line.trim_start();
            if t.starts_with("state =")
                || t.starts_with("pid =")
                || t.starts_with("last exit code =")
                || t.starts_with("path =")
                || t.starts_with("program =")
                || t.starts_with("arguments = {")
            {
                keep.push(line);
            }
        }
        if keep.is_empty() {
            println!("{s}");
        } else {
            for l in keep {
                println!("{l}");
            }
        }
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if err.contains("Could not find") || err.contains("not found") || err.is_empty() {
            println!("launchctl: job not loaded");
            println!();
            println!("load it with:");
            let sudo = if system { "sudo " } else { "" };
            println!("  {sudo}launchctl bootstrap {scope} {}", path.display());
        } else {
            println!("launchctl: {err}");
        }
    }
    Ok(())
}

pub fn uninstall(system: bool, label: Option<String>) -> Result<()> {
    let label = label.unwrap_or_else(|| DEFAULT_LABEL.to_string());
    let path = plist_path(system, &label)?;
    if !path.exists() {
        bail!("plist not found at {}", path.display());
    }
    let scope = if system { "system" } else { "gui/$UID" };
    let sudo = if system { "sudo " } else { "" };
    eprintln!("stop before deleting with:");
    eprintln!("  {sudo}launchctl bootout {scope}/{label}");
    eprintln!();
    std::fs::remove_file(&path)
        .with_context(|| format!("remove {}", path.display()))?;
    eprintln!("removed {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_plist_includes_label_preset_and_bin() {
        let p = render_plist(
            &InstallOpts {
                preset: "silent".into(),
                system: false,
                label: Some("test.label".into()),
                print: true,
            },
            "/usr/local/bin/mac_fan_mpc",
        );
        assert!(p.contains("<string>test.label</string>"));
        assert!(p.contains("<string>silent</string>"));
        assert!(p.contains("/usr/local/bin/mac_fan_mpc"));
        assert!(p.contains("auto-fan"));
        assert!(p.contains("<key>RunAtLoad</key>"));
        assert!(p.contains("/tmp/mac_fan_mpc.out.log"));
    }

    #[test]
    fn render_plist_system_writes_to_var_log() {
        let p = render_plist(
            &InstallOpts {
                preset: "silent".into(),
                system: true,
                label: None,
                print: true,
            },
            "/usr/local/bin/mac_fan_mpc",
        );
        assert!(p.contains("/var/log/mac_fan_mpc.out.log"));
        assert!(p.contains("<string>com.user.mac_fan_mpc.autofan</string>"));
    }

    #[test]
    fn plist_path_user_vs_system() {
        let user = plist_path(false, "foo.bar").unwrap();
        let sys = plist_path(true, "foo.bar").unwrap();
        assert!(user.to_string_lossy().contains("/Library/LaunchAgents/foo.bar.plist"));
        assert_eq!(
            sys.to_string_lossy(),
            "/Library/LaunchDaemons/foo.bar.plist"
        );
    }
}
