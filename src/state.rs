use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PersistedState {
    #[serde(default)]
    pub last_tab: Option<String>,
    #[serde(default)]
    pub process_sort: Option<String>,
    #[serde(default)]
    pub process_filter: Option<String>,
    #[serde(default)]
    pub alert_temp: Option<f32>,
    #[serde(default)]
    pub alert_cpu: Option<f32>,
    #[serde(default)]
    pub pinned_pids: Vec<u32>,
}

pub fn state_path() -> PathBuf {
    if let Some(home) = dirs::home_dir() {
        home.join(".config").join("mac_fan_mpc").join("state.json")
    } else {
        PathBuf::from(".mac_fan_mpc_state.json")
    }
}

pub fn load(path: &Path) -> PersistedState {
    if !path.exists() {
        return PersistedState::default();
    }
    let body = match std::fs::read_to_string(path) {
        Ok(b) => b,
        Err(_) => return PersistedState::default(),
    };
    serde_json::from_str(&body).unwrap_or_default()
}

pub fn save(path: &Path, state: &PersistedState) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("create dir {}", dir.display()))?;
    }
    let body = serde_json::to_string_pretty(state)?;
    std::fs::write(path, body).with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn roundtrip_state() {
        let dir = env::temp_dir().join(format!("mfm_test_{}", std::process::id()));
        let path = dir.join("state.json");
        let _ = std::fs::remove_dir_all(&dir);
        let s = PersistedState {
            last_tab: Some("cpu".into()),
            process_sort: Some("memory".into()),
            process_filter: Some("kernel".into()),
            alert_temp: Some(82.5),
            alert_cpu: Some(95.0),
            pinned_pids: vec![42, 1337, 99999],
        };
        save(&path, &s).unwrap();
        let back = load(&path);
        assert_eq!(back.last_tab.as_deref(), Some("cpu"));
        assert_eq!(back.process_sort.as_deref(), Some("memory"));
        assert_eq!(back.process_filter.as_deref(), Some("kernel"));
        assert_eq!(back.alert_temp, Some(82.5));
        assert_eq!(back.alert_cpu, Some(95.0));
        assert_eq!(back.pinned_pids, vec![42, 1337, 99999]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_returns_default() {
        let path = env::temp_dir().join("__nope_mfm_does_not_exist__.json");
        let s = load(&path);
        assert!(s.last_tab.is_none());
        assert!(s.alert_temp.is_none());
    }

    #[test]
    fn corrupt_file_returns_default() {
        let dir = env::temp_dir().join(format!("mfm_corrupt_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        std::fs::write(&path, "{ this is not json").unwrap();
        let s = load(&path);
        assert!(s.last_tab.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
