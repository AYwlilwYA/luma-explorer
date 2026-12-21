use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

thread_local! {static HISTORY:Cell<usize>=const{Cell::new(0)};}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub scheme: usize,
    pub font: u16,
    pub font_family: String,
    pub bright_bold: bool,
    pub blink: bool,
    pub default_cmd: bool,
    pub history: usize,
    pub confirm_paste: bool,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            scheme: 0,
            font: 16,
            font_family: String::new(),
            bright_bold: true,
            blink: true,
            default_cmd: false,
            history: 0,
            confirm_paste: true,
        }
    }
}

pub fn history() -> Option<usize> {
    let n = HISTORY.get();
    (n != 0).then_some(n)
}
fn path() -> Result<PathBuf, String> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("LumaShell").join("terminal-v5.json"))
        .ok_or_else(|| "无法找到本机个人设置目录".to_owned())
}
impl Prefs {
    pub fn apply(&self) {
        HISTORY.set(self.history);
        crate::palette::apply(self.scheme, self.bright_bold);
    }
    fn valid(&self) -> bool {
        self.scheme < crate::palette::SCHEMES.len()
            && (10..=34).contains(&self.font)
            && self.font_family.encode_utf16().count() <= 128
            && !self.font_family.chars().any(char::is_control)
            && (self.history == 0 || (128..=6000).contains(&self.history))
    }
    fn read(p: &Path) -> Result<Self, String> {
        match fs::metadata(p) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Ok(meta) if meta.is_file() && meta.len() <= 65536 => {}
            _ => return Err("配置文件无法读取或超出大小限制".into()),
        }
        fs::read(p)
            .ok()
            .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            .filter(Self::valid)
            .ok_or_else(|| "配置格式无效，暂用默认值".to_owned())
    }
    fn read_current(p: &Path) -> Result<Self, String> {
        if matches!(p.try_exists(), Ok(false)) {
            return Self::read(&p.with_file_name("terminal-v4.json"));
        }
        Self::read(p)
    }
    pub fn load() -> Self {
        path()
            .and_then(|p| Self::read_current(&p))
            .unwrap_or_else(|e| {
                tracing::warn!(reason=%e,"读取终端设置失败");
                Self::default()
            })
    }
    pub fn saved_family() -> Result<String, String> {
        Self::read_current(&path()?).map(|prefs| prefs.font_family)
    }
    pub fn save(&self) -> Result<(), String> {
        self.save_to(&path()?)
    }
    fn save_to(&self, p: &Path) -> Result<(), String> {
        if !self.valid() {
            return Err("设置值超出可用范围".into());
        }
        let dir = p.parent().ok_or("设置目录不可用")?;
        fs::create_dir_all(dir).map_err(|_| "无法创建设置目录")?;
        #[cfg(windows)]
        let _guard = {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x04000000;
            OpenOptions::new()
                .create_new(true)
                .write(true)
                .share_mode(0)
                .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
                .open(p.with_extension("lock"))
                .map_err(|_| "终端设置正被占用或不可写，请重试")?
        };
        let source = if p.file_name().is_some_and(|n| n == "terminal-v5.json")
            && matches!(p.try_exists(), Ok(false))
        {
            p.with_file_name("terminal-v4.json")
        } else {
            p.to_owned()
        };
        let mut value = serde_json::to_value(self).map_err(|_| "无法编码设置")?;
        if source.try_exists().map_err(|_| "无法检查原配置")? {
            Self::read(&source)?;
            let old: serde_json::Value = serde_json::from_slice(
                &fs::read(&source).map_err(|_| "无法读取原配置")?,
            ).map_err(|_| "无法解析原配置")?;
            for (key, field) in old.as_object().ok_or("终端配置无效")? {
                if value.get(key).is_none() {
                    value[key] = field.clone();
                }
            }
        }
        let data = serde_json::to_vec(&value).map_err(|_| "无法编码设置")?;
        if data.len() > 65536 {
            return Err("终端配置超出大小限制".into());
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp = p.with_extension(format!("{}.{nonce}.tmp", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|_| "写入失败，请检查设置目录")?;
        file.write_all(&data)
            .and_then(|_| file.sync_all())
            .map_err(|_| "未保存，原设置仍有效")?;
        drop(file);
        fs::rename(&tmp, p).map_err(|_| "无法替换设置文件，原设置仍有效".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_preferences_keep_size_and_use_automatic_family() {
        let mut prefs: Prefs = serde_json::from_str(r#"{"font":20,"blink":false}"#).unwrap();
        assert!(prefs.valid() && prefs.font_family.is_empty() && prefs.font == 20 && !prefs.blink);
        prefs.font_family = "Consolas\0suffix".into();
        assert!(!prefs.valid());
    }
    #[test]
    fn invalid_values_are_rejected() {
        let mut p = Prefs {
            scheme: usize::MAX,
            ..Default::default()
        };
        assert!(!p.valid());
        p.scheme = 0;
        p.font = 0;
        assert!(!p.valid());
        p.font = 16;
        for x in [1, 127, 6001] {
            p.history = x;
            assert!(!p.valid())
        }
    }
    #[test]
    fn read_legacy_only_until_first_save() {
        let dir = std::env::temp_dir().join(format!(
            "luma-v5-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let old = dir.join("terminal-v4.json");
        let current = dir.join("terminal-v5.json");
        let mut p = Prefs {
            font: 19,
            ..Default::default()
        };
        p.save_to(&old).unwrap();
        assert_eq!(Prefs::read_current(&current).unwrap(), p);
        assert!(!current.exists());
        p.font = 17;
        p.save_to(&current).unwrap();
        assert_eq!(Prefs::read_current(&current).unwrap(), p);
        assert_eq!(Prefs::read(&old).unwrap().font, 19);
    }
    #[test]
    fn roundtrip_preserves_values() {
        let path = std::env::temp_dir().join(format!("luma-v4-test-{}.json", std::process::id()));
        assert!(!path.exists());
        let mut p = Prefs {
            font: 22,
            font_family: "Consolas".into(),
            scheme: 1,
            history: 4096,
            default_cmd: true,
            ..Default::default()
        };
        p.save_to(&path).unwrap();
        assert_eq!(Prefs::read(&path).unwrap(), p);
        p.history = 0;
        p.blink = false;
        p.save_to(&path).unwrap();
        let mut invalid = p.clone();
        invalid.font = 0;
        assert!(invalid.save_to(&path).is_err());
        assert_eq!(Prefs::read(&path).unwrap(), p);
    }
}
