use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::*;
use windows::core::PCWSTR;

const ROOTS: [&str; 3] = ["Folder", "Directory", "Drive"];
const NAMES: [&str; 3] = ["", "DelegateExecute", "LumaShellManaged"];
const BACKUP: &str = "LumaShellRestoreV2";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Value(u32, Vec<u8>);
type Values = [Option<Value>; 3];

#[derive(Serialize, Deserialize)]
struct Backup {
    before: Values,
    applied: Values,
}

trait Registry {
    fn get(&self, root: &str, name: &str) -> Result<Option<Value>, String>;
    fn set(&mut self, root: &str, name: &str, val: Option<&Value>) -> Result<(), String>;
}

fn string_value(data: &str) -> Option<Value> {
    let bytes = data
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    Some(Value(REG_SZ.0, bytes))
}

fn change(db: &mut impl Registry, command: Option<&str>) -> Result<(), String> {
    change_owned(db, command, None)
}

fn change_owned(db: &mut impl Registry, command: Option<&str>, owner: Option<&str>) -> Result<(), String> {
    let mut plan = Vec::new();
    for root in ROOTS {
        let current = [
            db.get(root, NAMES[0])?,
            db.get(root, NAMES[1])?,
            db.get(root, NAMES[2])?,
        ];
        let saved = db.get(root, BACKUP)?;
        let backup = match &saved {
            Some(Value(t, bytes)) if *t == REG_BINARY.0 => Some(
                serde_json::from_slice::<Backup>(bytes)
                    .map_err(|e| format!("{root} 恢复记录无效: {e}"))?,
            ),
            Some(_) => return Err(format!("{root} 恢复记录类型异常")),
            None => None,
        };
        if let Some(expected) = owner {
            let ours = string_value(expected);
            if !backup.as_ref().is_some_and(|b| b.applied[0] == ours) {
                if current[0] == ours {
                    return Err(format!("{root} 缺少匹配的还原记录"));
                }
                continue;
            }
            if current[2] != backup.as_ref().unwrap().applied[2] && current[0] == ours {
                return Err(format!("{root} 管理标记已变更"));
            }
        }
        if let Some(cmd) = command {
            if let Some(old) = &backup {
                if current != old.applied {
                    return Err(format!("{root} 关联已由其他程序更新，保留当前设置"));
                }
            }
            let next = [
                string_value(cmd),
                string_value(""),
                Some(Value(REG_DWORD.0, 1u32.to_le_bytes().to_vec())),
            ];
            let record = Backup {
                before: backup.map(|v| v.before).unwrap_or_else(|| current.clone()),
                applied: next.clone(),
            };
            let bytes = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
            plan.push((root, BACKUP, saved, Some(Value(REG_BINARY.0, bytes))));
            for (i, name) in NAMES.iter().copied().enumerate() {
                plan.push((root, name, current[i].clone(), next[i].clone()));
            }
        } else if let Some(old) = backup {
            if current[2] != old.applied[2] {
                tracing::warn!("跳过管理标记已变更的 {root}");
                continue;
            }
            for (i, name) in NAMES.iter().copied().enumerate() {
                if current[i] == old.applied[i] {
                    plan.push((root, name, current[i].clone(), old.before[i].clone()));
                }
            }
            plan.push((root, BACKUP, saved, None));
        } else if current[2].is_some() {
            tracing::warn!("缺少 {root} 原值备份，保留旧版关联");
        }
    }
    plan.retain(|(_, _, before, after)| before != after);
    for (idx, (root, name, before, after)) in plan.iter().enumerate() {
        let attempt = db.get(root, name).and_then(|now| {
            if now != *before {
                return Err(format!("{root} 关联已变化"));
            }
            db.set(root, name, after.as_ref())
        });
        if let Err(e) = attempt {
            for (r, n, old, applied) in plan[..idx].iter().rev() {
                if db.get(r, n).is_ok_and(|v| v == *applied) {
                    if let Err(rollback) = db.set(r, n, old.as_ref()) {
                        return Err(format!("{e}, 回滚失败: {rollback}"));
                    }
                }
            }
            return Err(e);
        }
    }
    Ok(())
}

struct UserClasses;
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn path(root: &str) -> Vec<u16> {
    wide(&format!(r"Software\Classes\{root}\shell\open\command"))
}

pub(crate) mod login;
pub mod desktop_policy;

struct UserKey(fn(&str) -> Vec<u16>);

impl Registry for UserClasses {
    fn get(&self, root: &str, name: &str) -> Result<Option<Value>, String> {
        UserKey(path).get(root, name)
    }

    fn set(&mut self, root: &str, name: &str, value: Option<&Value>) -> Result<(), String> {
        UserKey(path).set(root, name, value)
    }
}

impl Registry for UserKey {
    fn get(&self, root: &str, name: &str) -> Result<Option<Value>, String> {
        let sub = (self.0)(root);
        let key_name = wide(name);
        let name_w = PCWSTR(key_name.as_ptr());
        let mut raw = HKEY::default();
        unsafe {
            let rc = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                Some(0),
                KEY_QUERY_VALUE,
                &mut raw,
            );
            if rc == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            rc.ok().map_err(|e| format!("读取 {root} 失败: {e}"))?;
            let key = Key(raw);
            let mut ty = REG_VALUE_TYPE::default();
            let mut len = 0;
            let rc = RegQueryValueExW(key.0, name_w, None, Some(&mut ty), None, Some(&mut len));
            if rc == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            rc.ok().map_err(|e| format!("查询 {root} 失败: {e}"))?;
            let mut data = vec![0; len as usize];
            RegQueryValueExW(
                key.0,
                name_w,
                None,
                Some(&mut ty),
                Some(data.as_mut_ptr()),
                Some(&mut len),
            )
            .ok()
            .map_err(|e| format!("读取 {root} 值失败: {e}"))?;
            data.truncate(len as usize);
            Ok(Some(Value(ty.0, data)))
        }
    }
    fn set(&mut self, root: &str, name: &str, val: Option<&Value>) -> Result<(), String> {
        let sub = (self.0)(root);
        let key_name = wide(name);
        let name_w = PCWSTR(key_name.as_ptr());
        let mut raw = HKEY::default();
        unsafe {
            RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), &mut raw)
                .ok()
                .map_err(|e| format!("打开 {root} 失败: {e}"))?;
            let key = Key(raw);
            match val {
                Some(Value(ty, bytes)) => {
                    RegSetValueExW(key.0, name_w, None, REG_VALUE_TYPE(*ty), Some(bytes))
                }
                None => RegDeleteValueW(key.0, name_w),
            }
            .ok()
            .map_err(|e| format!("写入 {root} 失败: {e}"))
        }
    }
}

pub(super) fn update(cmd: Option<&str>) -> Result<(), String> {
    update_scoped(cmd, None)
}

pub(crate) fn owns(files: &std::path::Path) -> Result<bool, String> {
    let owner = string_value(&format!("\"{}\" \"%1\"", files.display()));
    let mut count = 0;
    for root in ROOTS {
        if UserClasses.get(root, "")? == owner && UserClasses.get(root, "LumaShellManaged")? == Some(Value(REG_DWORD.0, 1u32.to_le_bytes().to_vec())) {
            count += 1;
        }
    }
    Ok(count == ROOTS.len())
}

pub fn restore_installation(files: &std::path::Path) -> Result<(), String> {
    let owner = format!("\"{}\" \"%1\"", files.display());
    update_scoped(None, Some(&owner))
}

fn update_scoped(cmd: Option<&str>, owner: Option<&str>) -> Result<(), String> {
    use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().map_err(|_| "关联锁异常".to_string())?;
    let result = match owner {
        Some(_) => change_owned(&mut UserClasses, cmd, owner),
        None => change(&mut UserClasses, cmd),
    };
    if let Err(e) = &result {
        tracing::error!("文件关联更新失败: {e}");
    } else {
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Fake {
        values: std::collections::HashMap<(String, String), Value>,
        fail_once: bool,
    }
    impl Registry for Fake {
        fn get(&self, root: &str, name: &str) -> Result<Option<Value>, String> {
            Ok(self
                .values
                .get(&(root.to_owned(), name.to_owned()))
                .cloned())
        }
        fn set(&mut self, root: &str, name: &str, val: Option<&Value>) -> Result<(), String> {
            if self.fail_once && root == "Drive" && name == "DelegateExecute" {
                self.fail_once = false;
                return Err("写失败".into());
            }
            let key = (root.to_owned(), name.to_owned());
            if let Some(v) = val {
                self.values.insert(key, v.clone());
            } else {
                self.values.remove(&key);
            }
            Ok(())
        }
    }
    #[test]
    fn uninstall_owns_only_its_command() {
        let mut db = Fake::default();
        change(&mut db, Some("other")).unwrap();
        let before = db.values.clone();
        change_owned(&mut db, None, Some("ours")).unwrap();
        assert_eq!(db.values, before);
        change_owned(&mut db, None, Some("other")).unwrap();
        assert!(db.values.is_empty());
        db.set("Drive", "", string_value("ours").as_ref()).unwrap();
        assert!(change_owned(&mut db, None, Some("ours")).is_err());
    }
    #[test]
    fn preserve_custom_and_unmanaged_values() {
        let mut db = Fake::default();
        db.set("Folder", "", string_value("prior").as_ref())
            .unwrap();
        db.set("Drive", "other", Some(&Value(3, vec![1, 2])))
            .unwrap();
        let initial = db.values.clone();
        change(&mut db, None).unwrap();
        assert_eq!(db.values, initial);
        change(&mut db, Some("one")).unwrap();
        change(&mut db, Some("two")).unwrap();
        change(&mut db, None).unwrap();
        assert_eq!(db.values, initial);
        change(&mut db, Some("three")).unwrap();
        db.set("Folder", "", string_value("third party").as_ref())
            .unwrap();
        assert!(change(&mut db, Some("four")).is_err());
        change(&mut db, None).unwrap();
        assert_eq!(db.get("Folder", "").unwrap(), string_value("third party"));
    }
    #[test]
    fn partial_write_rolls_back() {
        let mut db = Fake {
            fail_once: true,
            ..Default::default()
        };
        assert!(change(&mut db, Some("one")).is_err());
        assert!(db.values.is_empty());
    }
}
