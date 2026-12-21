//! Persistent user configuration store (`%APPDATA%\LumaShell\config.json`).

use shell_protocol::ShellConfig;
use std::fs;
use std::path::PathBuf;

pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("LumaShell").join("config.json")
    }

    pub fn load_or_default(&self) -> ShellConfig {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return ShellConfig::default();
        };
        serde_json::from_str::<ShellConfig>(&raw).unwrap_or_default()
    }

    pub fn save(&self, cfg: &ShellConfig) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let payload = serde_json::to_string_pretty(cfg)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(&tmp, payload)?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_protocol::DockStyle;

    #[test]
    fn config_store_roundtrip() {
        let p = std::env::temp_dir().join(format!("lumashell_cfg_{}.json", std::process::id()));
        let store = ConfigStore::new(p.clone());
        assert_eq!(store.load_or_default().dock_style, DockStyle::ExpandedCompact);

        let updated = ShellConfig {
            schema_version: 1,
            dock_style: DockStyle::DetailedPill,
            pinned_tiles: Vec::new(),
            ..ShellConfig::default()
        };
        store.save(&updated).unwrap();
        assert_eq!(store.load_or_default(), updated);
        let _ = fs::remove_file(&p);
    }
}
