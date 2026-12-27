use std::path::{Path, PathBuf};
use windows::{
    Win32::{
        NetworkManagement::{NetManagement::NetApiBufferFree, WNet::*},
        Security::*,
        Storage::FileSystem::*,
        System::WindowsProgramming::GetComputerNameW,
    },
    core::{BOOL, HSTRING, PCWSTR, PWSTR},
};

#[derive(Debug, Clone)]
pub struct Entry {
    pub unc: String,
    pub inherited: bool,
    pub rules: Vec<String>,
    pub root: PathBuf,
    access: Option<Access>,
    resolved: Vec<bool>,
}

#[derive(Debug, Clone, Default)]
pub struct Page {
    pub request: u64,
    pub result: Option<Result<Vec<Entry>, u32>>,
    pub index: usize,
    pub rule: usize,
    pub draft: Option<u32>,
    pub list: Option<usize>,
    pub picker: Option<usize>,
    pub candidates: Option<Result<Vec<Member>, u32>>,
    pub adding: Option<usize>,
    pub removing: bool,
    selected: Option<String>,
    selected_ace: Option<Vec<u8>>,
}

impl Page {
    pub fn current(&self) -> Option<&Entry> {
        self.result.as_ref()?.as_ref().ok()?.get(self.index)
    }
    pub fn begin(&mut self) -> u64 {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.request = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(entry) = self.current() {
            let selected = entry.unc.clone();
            self.selected_ace = entry.key(self.rule);
            self.selected = Some(selected);
        }
        self.picker = None;
        self.candidates = None;
        self.adding = None;
        self.removing = false;
        self.list = None;
        self.draft = None;
        self.result = None;
        self.request
    }
    pub fn accept(&mut self, id: u64, result: Result<Vec<Entry>, u32>) {
        if id != self.request {
            return;
        }
        self.result = Some(result);
        let matched = self.selected.take().and_then(|key| {
            self.result
                .as_ref()?
                .as_ref()
                .ok()?
                .iter()
                .position(|e| e.unc == key)
        });
        self.index = matched.unwrap_or(0);
        let key = self.selected_ace.take();
        self.rule = matched
            .and_then(|_| {
                let e = self.current()?;
                let key = key?;
                let mut matching = (0..e.rules.len()).filter(|&i| e.key(i).as_ref() == Some(&key));
                let found = matching.next()?;
                matching.next().is_none().then_some(found)
            })
            .unwrap_or(0);
    }
    pub fn choose(&mut self, index: usize) {
        if self
            .current()
            .is_some_and(|entry| index < entry.rules.len())
        {
            self.rule = index;
            self.draft = None;
            self.picker = None;
            self.candidates = None;
            self.adding = None;
            self.removing = false;
            self.list = None;
        }
    }
    pub fn advance(&mut self, rule: bool) {
        self.picker = None;
        self.candidates = None;
        self.adding = None;
        self.removing = false;
        self.list = None;
        self.draft = None;
        if rule {
            let n = self.current().map_or(0, |e| e.rules.len());
            self.rule = (self.rule + 1) % n.max(1);
        } else {
            let n = self
                .result
                .as_ref()
                .and_then(|v| v.as_ref().ok())
                .map_or(0, Vec::len);
            self.index = (self.index + 1) % n.max(1);
            self.rule = 0;
        }
    }
}

pub fn message(code: u32) -> String {
    match code {
        5 => "当前账户无权查看本机共享详情".into(),
        2114 => "本机文件共享服务未运行".into(),
        2250 | 1201 => "网络驱动器已断开，请重新连接".into(),
        _ => format!("未能读取共享信息（错误 {code}）"),
    }
}

fn path_under(path: &Path, base: &Path, host: &str, name: &str) -> Option<String> {
    if !base.is_absolute() || name.is_empty() {
        return None;
    }
    let mut rest = path.components();
    for part in base.components() {
        if !part
            .as_os_str()
            .eq_ignore_ascii_case(rest.next()?.as_os_str())
        {
            return None;
        }
    }
    if rest
        .clone()
        .any(|v| !matches!(v, std::path::Component::Normal(_)))
    {
        return None;
    }
    let mut unc = PathBuf::from(format!(r"\\{host}\{name}"));
    unc.extend(rest);
    unc.into_os_string().into_string().ok()
}

pub fn rights(mask: u32) -> String {
    match mask {
        0x1f01ff | 0x10000000 => "完全控制".into(),
        0x1301bf => "更改".into(),
        0x1200a9 | 0x120089 | 0x80000000 => "读取".into(),
        _ => format!("自定义 0x{mask:08X}"),
    }
}

pub const LEVELS: [(u32, &str); 3] = [
    (0x1200a9, "读取"),
    (0x1301bf, "更改"),
    (0x1f01ff, "完全控制"),
];

#[derive(Clone, Debug, PartialEq)]
struct Access {
    name: String,
    entries: Vec<Vec<u8>>,
}

fn snapshot(item: &SHARE_INFO_502, name: String) -> Option<Access> {
    let sd = item.shi502_security_descriptor;
    unsafe {
        if sd.0.is_null() || !IsValidSecurityDescriptor(sd).as_bool() {
            return None;
        }
        let (mut present, mut defaulted, mut acl) =
            (BOOL::default(), BOOL::default(), std::ptr::null_mut());
        GetSecurityDescriptorDacl(sd, &mut present, &mut acl, &mut defaulted).ok()?;
        if !present.as_bool() || acl.is_null() || !IsValidAcl(acl).as_bool() {
            return None;
        }
        let mut entries = Vec::new();
        for index in 0..(*acl).AceCount {
            let mut ptr = std::ptr::null_mut();
            GetAce(acl, index.into(), &mut ptr).ok()?;
            if ptr.is_null() {
                return None;
            }
            let size = (*ptr.cast::<ACE_HEADER>()).AceSize as usize;
            entries.push(std::slice::from_raw_parts(ptr.cast::<u8>(), size).to_vec());
        }
        Some(Access { name, entries })
    }
}

impl Entry {
    // 不按行号或显示名称恢复。允许与拒绝即使 SID 相同也要区分。
    fn key(&self, index: usize) -> Option<Vec<u8>> {
        let ace = self.access.as_ref()?.entries.get(index)?;
        if ace.len() < 16 || ace[0] > 1 {
            return None;
        }
        Some([&ace[..2], &ace[8..]].concat())
    }
    pub fn local_acl(&self) -> bool {
        !self.inherited
            && self.access.as_ref().is_some_and(|a| {
                a.entries
                    .iter()
                    .all(|v| v.len() >= 16 && v[0] <= 1 && v[1] == 0)
            })
    }
    pub fn editable(&self, index: usize) -> Option<u32> {
        if self.inherited || self.root.as_os_str().is_empty() {
            return None;
        }
        let ace = self.access.as_ref()?.entries.get(index)?;
        if !ace.starts_with(&[0, 0]) || !*self.resolved.get(index)? {
            return None;
        }
        let mask = u32::from_le_bytes(ace.get(4..8)?.try_into().ok()?);
        LEVELS.iter().any(|&(m, _)| m == mask).then_some(mask)
    }
}

#[derive(Debug, Clone)]
pub struct Change {
    before: Access,
    root: PathBuf,
    index: usize,
    mask: u32,
    op: Operation,
}

#[derive(Debug, Clone)]
enum Operation {
    Edit,
    Add(Member),
    Remove,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub name: String,
    pub group: bool,
    sid: Vec<u8>,
}

fn resolve(name: &str, group: bool) -> Option<Member> {
    let mut data = [0u32; 17];
    let mut domain = [0u16; 256];
    let (mut len, mut size, mut kind) = (68, 256, SID_NAME_USE::default());
    let sid = PSID(data.as_mut_ptr().cast());
    unsafe {
        LookupAccountNameW(
            PCWSTR::null(),
            &HSTRING::from(name),
            Some(sid),
            &mut len,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut size,
            &mut kind,
        )
        .ok()?;
        if !IsValidSid(sid).as_bool()
            || (if group {
                kind != SidTypeAlias && kind != SidTypeGroup
            } else {
                kind != SidTypeUser
            })
        {
            return None;
        }
        Some(Member {
            name: name.into(),
            group,
            sid: std::slice::from_raw_parts(sid.0.cast::<u8>(), GetLengthSid(sid) as usize)
                .to_vec(),
        })
    }
}

pub fn members() -> Result<Vec<Member>, u32> {
    use windows::Win32::NetworkManagement::NetManagement::*;
    let mut host = [0u16; 256];
    let mut len = 256;
    unsafe { GetComputerNameW(Some(PWSTR(host.as_mut_ptr())), &mut len) }.map_err(|_| 13u32)?;
    let host = String::from_utf16_lossy(&host[..len as usize]);
    let mut all = Vec::new();
    for group in [false, true] {
        let mut buf = Buffer(std::ptr::null_mut());
        let (mut n, mut total) = (0, 0);
        let code = unsafe {
            if group {
                NetLocalGroupEnum(
                    PCWSTR::null(),
                    0,
                    &mut buf.0,
                    u32::MAX,
                    &mut n,
                    &mut total,
                    None,
                )
            } else {
                NetUserEnum(
                    PCWSTR::null(),
                    1,
                    FILTER_NORMAL_ACCOUNT,
                    &mut buf.0,
                    u32::MAX,
                    &mut n,
                    &mut total,
                    None,
                )
            }
        };
        if code != 0 {
            return Err(code);
        }
        if n != 0 && buf.0.is_null() {
            return Err(13);
        }
        for i in 0..n as usize {
            let ptr = unsafe {
                if group {
                    (*buf.0.cast::<LOCALGROUP_INFO_0>().add(i)).lgrpi0_name
                } else {
                    let user = &*buf.0.cast::<USER_INFO_1>().add(i);
                    if user.usri1_flags.0 & UF_ACCOUNTDISABLE.0 != 0 {
                        continue;
                    }
                    user.usri1_name
                }
            };
            if ptr.is_null() {
                continue;
            }
            let name = unsafe { ptr.to_string() }.map_err(|_| 13u32)?;
            if let Some(member) = resolve(&format!(r"{host}\{name}"), group).or_else(|| {
                group
                    .then(|| resolve(&format!(r"BUILTIN\{name}"), true))
                    .flatten()
            }) {
                all.push(member);
            }
        }
    }
    all.sort_by_key(|a| {
        (
            a.group,
            a.name
                .rsplit('\\')
                .next()
                .unwrap_or_default()
                .to_lowercase(),
        )
    });
    Ok(all)
}

impl Page {
    pub fn accept_members(
        &mut self,
        request: u64,
        share: usize,
        mut result: Result<Vec<Member>, u32>,
    ) {
        if self.request != request
            || self.index != share
            || self.picker.is_none()
            || self.candidates.is_some()
        {
            return;
        }
        let Some(access) = self.current().and_then(|e| e.access.as_ref()) else {
            return;
        };
        if let Ok(all) = &mut result {
            all.retain(|m| {
                !access
                    .entries
                    .iter()
                    .any(|v| v.get(8..) == Some(m.sid.as_slice()))
            });
        }
        self.candidates = Some(result);
    }
    pub fn member(&self, index: usize) -> Option<&Member> {
        self.candidates.as_ref()?.as_ref().ok()?.get(index)
    }
    pub fn membership(
        &self,
        request: u64,
        share: usize,
        index: usize,
        mask: u32,
    ) -> Option<Change> {
        let entry = self.current()?;
        if self.request != request || self.index != share || !entry.local_acl() {
            return None;
        }
        let op = if self.removing
            && self.rule == index
            && mask == 0
            && entry.editable(index).is_some()
        {
            Operation::Remove
        } else if self.adding == Some(index)
            && self.draft == Some(mask)
            && LEVELS.iter().any(|x| x.0 == mask)
        {
            Operation::Add(self.member(index)?.clone())
        } else {
            return None;
        };
        Some(Change {
            before: entry.access.clone()?,
            root: entry.root.clone(),
            index,
            mask,
            op,
        })
    }
    pub fn begin_edit(&mut self, change: &Change) -> u64 {
        let id = self.begin();
        if let Operation::Add(m) = &change.op {
            self.selected_ace = Some([&[0, 0][..], m.sid.as_slice()].concat());
        }
        id
    }
    pub fn confirmed(&self, request: u64, share: usize, rule: usize, mask: u32) -> Option<Change> {
        if self.list.is_some()
            || self.removing
            || self.adding.is_some()
            || self.picker.is_some()
            || (self.request, self.index, self.rule, self.draft)
                != (request, share, rule, Some(mask))
        {
            return None;
        }
        self.change()
    }
    fn change(&self) -> Option<Change> {
        let e = self.current()?;
        let mask = self.draft?;
        if e.editable(self.rule)? == mask || !LEVELS.iter().any(|&(m, _)| m == mask) {
            return None;
        }
        Some(Change {
            before: e.access.clone()?,
            root: e.root.clone(),
            index: self.rule,
            mask,
            op: Operation::Edit,
        })
    }
}

impl Change {
    fn load(&self, expected: &Access) -> Result<Buffer, u32> {
        let name = HSTRING::from(&self.before.name);
        let mut buffer = Buffer(std::ptr::null_mut());
        unsafe {
            let code = NetShareGetInfo(PCWSTR::null(), &name, 502, &mut buffer.0);
            if code != 0 {
                return Err(code);
            }
            if buffer.0.is_null() {
                return Err(13);
            }
            let item = &*buffer.0.cast::<SHARE_INFO_502>();
            if item.shi502_type.0 & (STYPE_MASK.0 | STYPE_SPECIAL.0) != 0
                || item.shi502_path.is_null()
                || item.shi502_netname.is_null()
                || PathBuf::from(item.shi502_path.to_string().map_err(|_| 13u32)?) != self.root
                || snapshot(item, item.shi502_netname.to_string().map_err(|_| 13u32)?).as_ref()
                    != Some(expected)
            {
                return Err(1306);
            }
        }
        Ok(buffer)
    }

    pub fn apply(&self) -> Result<(), u32> {
        // 在最新共享快照上修改允许项，保留拒绝项和原有顺序。
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().map_err(|_| 13u32)?;
        let mut expected = self.before.clone();
        match &self.op {
            Operation::Add(m) => {
                if resolve(&m.name, m.group).as_ref() != Some(m)
                    || expected
                        .entries
                        .iter()
                        .any(|v| v.get(8..) == Some(m.sid.as_slice()))
                {
                    return Err(1306);
                }
                let mut ace = vec![0, 0];
                ace.extend_from_slice(&((8 + m.sid.len()) as u16).to_le_bytes());
                ace.extend_from_slice(&self.mask.to_le_bytes());
                ace.extend_from_slice(&m.sid);
                expected.entries.push(ace);
            }
            Operation::Remove => {
                if !expected
                    .entries
                    .get(self.index)
                    .is_some_and(|v| v.starts_with(&[0, 0]))
                {
                    return Err(87);
                }
                expected.entries.remove(self.index);
            }
            Operation::Edit => {
                let entry = expected.entries.get_mut(self.index).ok_or(87u32)?;
                if !entry.starts_with(&[0, 0]) || !LEVELS.iter().any(|&(m, _)| m == self.mask) {
                    return Err(87);
                }
                entry
                    .get_mut(4..8)
                    .ok_or(87u32)?
                    .copy_from_slice(&self.mask.to_le_bytes());
            }
        }
        let buffer = self.load(&self.before)?;
        unsafe {
            let original = (*buffer.0.cast::<SHARE_INFO_502>()).shi502_security_descriptor;
            let mut storage = replace_acl(original, &expected.entries)?;
            let sd = PSECURITY_DESCRIPTOR(storage.as_mut_ptr().cast());
            let info = SHARE_INFO_1501 {
                shi1501_reserved: 0,
                shi1501_security_descriptor: sd,
            };
            let code = NetShareSetInfo(
                PCWSTR::null(),
                &HSTRING::from(&self.before.name),
                1501,
                std::ptr::from_ref(&info).cast(),
                None,
            );
            if code != 0 {
                return Err(code);
            }
        }
        self.load(&expected).map(|_| ()).map_err(|_| 299u32)
    }
}

// 保留所有者、组、审核与控制位，仅替换访问列表。空列表不等同于空指针。
fn replace_acl(sd: PSECURITY_DESCRIPTOR, entries: &[Vec<u8>]) -> Result<Vec<u32>, u32> {
    unsafe {
        let (mut control, mut revision) = (0, 0);
        GetSecurityDescriptorControl(sd, &mut control, &mut revision).map_err(|_| 13u32)?;
        let mut abs = SECURITY_DESCRIPTOR {
            Revision: revision as u8,
            Control: SECURITY_DESCRIPTOR_CONTROL(control & !SE_SELF_RELATIVE.0),
            ..Default::default()
        };
        let (mut present, mut defaulted, mut old) =
            (BOOL::default(), BOOL::default(), std::ptr::null_mut());
        GetSecurityDescriptorOwner(sd, &mut abs.Owner, &mut defaulted).map_err(|_| 13u32)?;
        GetSecurityDescriptorGroup(sd, &mut abs.Group, &mut defaulted).map_err(|_| 13u32)?;
        GetSecurityDescriptorSacl(sd, &mut present, &mut abs.Sacl, &mut defaulted)
            .map_err(|_| 13u32)?;
        GetSecurityDescriptorDacl(sd, &mut present, &mut old, &mut defaulted).map_err(|_| 13u32)?;
        if old.is_null() || !present.as_bool() {
            return Err(13);
        }
        let size = std::mem::size_of::<ACL>() + entries.iter().map(Vec::len).sum::<usize>();
        if size > u16::MAX as usize {
            return Err(87);
        }
        let mut acl = vec![0u32; size.div_ceil(4)];
        abs.Dacl = acl.as_mut_ptr().cast();
        let version = ACE_REVISION((*old).AclRevision as u32);
        InitializeAcl(abs.Dacl, size as u32, version).map_err(|_| 13u32)?;
        for v in entries {
            AddAce(
                abs.Dacl,
                version,
                u32::MAX,
                v.as_ptr().cast(),
                v.len() as u32,
            )
            .map_err(|_| 13u32)?;
        }
        let source = PSECURITY_DESCRIPTOR(std::ptr::from_mut(&mut abs).cast());
        if !IsValidSecurityDescriptor(source).as_bool() {
            return Err(13);
        }
        let mut size = 0;
        let _ = MakeSelfRelativeSD(source, None, &mut size);
        if size == 0 {
            return Err(13);
        }
        let mut bytes = vec![0u32; (size as usize).div_ceil(4)];
        MakeSelfRelativeSD(
            source,
            Some(PSECURITY_DESCRIPTOR(bytes.as_mut_ptr().cast())),
            &mut size,
        )
        .map_err(|_| 13u32)?;
        Ok(bytes)
    }
}

fn rules(sd: PSECURITY_DESCRIPTOR, resolved: &mut Vec<bool>) -> Vec<String> {
    let mut result = vec![];
    unsafe {
        if sd.0.is_null() || !IsValidSecurityDescriptor(sd).as_bool() {
            return result;
        }
        let (mut present, mut defaulted, mut acl) =
            (BOOL::default(), BOOL::default(), std::ptr::null_mut());
        if GetSecurityDescriptorDacl(sd, &mut present, &mut acl, &mut defaulted).is_err() {
            return result;
        }
        if !present.as_bool() || acl.is_null() {
            return vec!["共享权限未设限制".into()];
        }
        if (*acl).AceCount == 0 {
            return vec!["空权限列表 · 拒绝访问".into()];
        }
        resolved.resize((*acl).AceCount as usize, false);
        for index in 0..(*acl).AceCount {
            let mut raw = std::ptr::null_mut();
            if GetAce(acl, index.into(), &mut raw).is_err() || raw.is_null() {
                result.push("无法读取规则".into());
                continue;
            }
            let ty = (*raw.cast::<ACE_HEADER>()).AceType;
            if ty > 1 {
                result.push("特殊规则 · 请在系统属性查看".into());
                continue;
            }
            let ace = raw.cast::<ACCESS_ALLOWED_ACE>();
            let sid = PSID(std::ptr::addr_of_mut!((*ace).SidStart).cast());
            let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
            let (mut n, mut m, mut kind) = (256, 256, SID_NAME_USE::default());
            let who = if LookupAccountSidW(
                PCWSTR::null(),
                sid,
                Some(PWSTR(name.as_mut_ptr())),
                &mut n,
                Some(PWSTR(domain.as_mut_ptr())),
                &mut m,
                &mut kind,
            )
            .is_ok()
            {
                resolved[index as usize] = true;
                let user = String::from_utf16_lossy(&name[..n as usize]);
                if m > 0 {
                    format!(
                        "{}\\{user}",
                        String::from_utf16_lossy(&domain[..m as usize])
                    )
                } else {
                    user
                }
            } else {
                "未知账户".into()
            };
            result.push(format!(
                "{}{} · {who}",
                if ty == 0 { "允许" } else { "拒绝" },
                rights((*ace).Mask)
            ));
        }
    }
    result
}

struct Buffer(*mut u8);
impl Drop for Buffer {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                NetApiBufferFree(Some(self.0.cast()));
            }
        }
    }
}

fn remote(unc: String) -> Vec<Entry> {
    vec![Entry {
        unc,
        inherited: false,
        rules: vec![],
        root: PathBuf::new(),
        access: None,
        resolved: vec![],
    }]
}

pub fn inspect(path: &Path) -> Result<Vec<Entry>, u32> {
    use std::path::{Component, Prefix};
    match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => {
                return Ok(remote(path.to_string_lossy().replacen(
                    r"\\?\UNC\",
                    r"\\",
                    1,
                )));
            }
            Prefix::Disk(drive) => {
                let root = HSTRING::from(format!("{}:\\", drive as char));
                if unsafe { GetDriveTypeW(&root) } == 4 {
                    let mut buffer = vec![0usize; 8192];
                    let mut size = std::mem::size_of_val(buffer.as_slice()) as u32;
                    let code = unsafe {
                        WNetGetUniversalNameW(
                            &HSTRING::from(path.as_os_str()),
                            UNIVERSAL_NAME_INFO_LEVEL,
                            buffer.as_mut_ptr().cast(),
                            &mut size,
                        )
                    };
                    if code.0 != 0 {
                        return Err(code.0);
                    }
                    let ptr = unsafe {
                        (*buffer.as_ptr().cast::<UNIVERSAL_NAME_INFOW>()).lpUniversalName
                    };
                    if ptr.is_null() {
                        return Err(13);
                    }
                    return Ok(remote(unsafe { ptr.to_string() }.map_err(|_| 13u32)?));
                }
            }
            _ => return Err(87),
        },
        _ => return Err(87),
    }
    let mut name = [0u16; 256];
    let mut size = name.len() as u32;
    unsafe { GetComputerNameW(Some(PWSTR(name.as_mut_ptr())), &mut size) }
        .map_err(|e| e.code().0 as u32)?;
    let host = String::from_utf16_lossy(&name[..size as usize]);
    let mut rows = Vec::new();
    let mut resume = 0;
    loop {
        let mut buf = Buffer(std::ptr::null_mut());
        let (mut read, mut total) = (0, 0);
        let old = resume;
        let code = unsafe {
            NetShareEnum(
                PCWSTR::null(),
                502,
                &mut buf.0,
                u32::MAX,
                &mut read,
                &mut total,
                Some(&mut resume),
            )
        };
        if code != 0 && code != 234 {
            return Err(code);
        }
        if read != 0 && buf.0.is_null() {
            return Err(13);
        }
        for i in 0..read {
            let item = unsafe { &*buf.0.cast::<SHARE_INFO_502>().add(i as usize) };
            let kind = item.shi502_type.0;
            if kind & (STYPE_MASK.0 | STYPE_SPECIAL.0) != 0
                || item.shi502_path.is_null()
                || item.shi502_netname.is_null()
            {
                continue;
            }
            let base = PathBuf::from(unsafe { item.shi502_path.to_string() }.map_err(|_| 13u32)?);
            let share = unsafe { item.shi502_netname.to_string() }.map_err(|_| 13u32)?;
            if let Some(unc) = path_under(path, &base, &host, &share) {
                let mut resolved = vec![];
                rows.push(Entry {
                    unc,
                    inherited: path.components().count() != base.components().count(),
                    rules: rules(item.shi502_security_descriptor, &mut resolved),
                    resolved,
                    access: snapshot(item, share),
                    root: base,
                });
            }
        }
        if code == 0 {
            break;
        }
        if resume == old {
            return Err(234);
        }
    }
    rows.sort_by(|a, b| {
        a.inherited
            .cmp(&b.inherited)
            .then_with(|| a.unc.cmp(&b.unc))
    });
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_follows_sid_and_kind_and_rejects_stale_confirmation() {
        let mut e = remote("test".into()).remove(0);
        e.root = PathBuf::from(r"C:\sample");
        e.rules = vec!["A".into(), "B".into(), "B denied".into()];
        e.resolved = vec![true, true, true];
        let ace = |ty, id| {
            let mut v = vec![0; 16];
            v[0] = ty;
            v[4..8].copy_from_slice(&LEVELS[0].0.to_le_bytes());
            v[15] = id;
            v
        };
        e.access = Some(Access {
            name: "test".into(),
            entries: vec![ace(0, 1), ace(0, 2), ace(1, 2)],
        });
        let mut page = Page::default();
        page.accept(0, Ok(vec![e.clone()]));
        page.list = Some(0);
        page.choose(1);
        page.draft = Some(LEVELS[1].0);
        assert!(page.confirmed(0, 0, 1, LEVELS[1].0).is_some());
        assert!(page.confirmed(0, 0, 1, LEVELS[2].0).is_none());
        assert!(page.confirmed(0, 0, 0, LEVELS[1].0).is_none());
        let id = page.begin();
        let entries = &mut e.access.as_mut().unwrap().entries;
        entries.swap(1, 2);
        entries[2][4..8].copy_from_slice(&LEVELS[1].0.to_le_bytes());
        e.rules.swap(1, 2);
        page.accept(id, Ok(vec![e.clone()]));
        assert_eq!(page.rule, 2);
        assert!(page.draft.is_none());
        page.draft = Some(LEVELS[0].0);
        assert!(page.confirmed(0, 0, 2, LEVELS[0].0).is_none());
        assert_eq!(e.editable(1), None);
        e.resolved[2] = false;
        assert_eq!(e.editable(2), None);
        let id = page.begin();
        e.access.as_mut().unwrap().entries[0] = ace(0, 2);
        page.accept(id, Ok(vec![e]));
        assert_eq!(page.rule, 0);
    }

    #[test]
    fn refresh_follows_the_selected_share_not_its_index() {
        let mut p = Page::default();
        let first = p.begin();
        p.accept(first, Ok(remote("B".into())));
        let next = p.begin();
        let mut entries = remote("A".into());
        entries.extend(remote("B".into()));
        p.accept(next, Ok(entries));
        assert_eq!(p.current().unwrap().unc, "B");
        let removed = p.begin();
        p.accept(removed, Ok(vec![]));
        assert!(p.current().is_none());
    }

    #[test]
    fn paths_respect_component_boundaries() {
        let base = Path::new(r"C:\Data");
        let map = |p: &str| path_under(Path::new(p), base, "PC", "Share");
        assert_eq!(map(r"c:\data\资料 甲").unwrap(), r"\\PC\Share\资料 甲");
        assert_eq!(map(r"c:\data").unwrap(), r"\\PC\Share");
        assert_eq!(map(r"C:\DataSet"), None);
        assert_eq!(map(r"C:\Data\..\other"), None);
        assert_eq!(map(r"D:\Data"), None);
        let unc = r"\\server\docs\folder";
        assert_eq!(inspect(Path::new(unc)).unwrap()[0].unc, unc);
    }

    #[test]
    fn late_results_cannot_replace_another_directory() {
        let mut p = Page::default();
        let old = p.begin();
        let new = p.begin();
        p.accept(new, Ok(remote("correct".into())));
        p.accept(old, Err(5));
        assert_eq!(p.current().unwrap().unc, "correct");
        p.advance(true);
        p.advance(false);
        assert_eq!(p.rule, 0);
        assert_eq!(p.index, 0);
        assert!(message(5).contains("无权"));
        assert_eq!(rights(0x1f01ff), "完全控制");
    }

    #[test]
    #[ignore = "专用客机临时共享目录"]
    fn sharing_guest() {
        let root = PathBuf::from(std::env::var_os("LUMA_SHARE_SAMPLE").unwrap());
        let rows = inspect(&root.join("Folder")).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(!rows[0].inherited);
        assert!(rows[1].inherited);
        assert!(rows[0].unc.ends_with(r"\LumaDirect"));
        assert!(rows[1].unc.ends_with(r"\LumaParent\Folder"));
        assert!(
            rows[0].rules.iter().any(|r| r.starts_with("允许读取")),
            "{:?}",
            rows[0].rules
        );
        assert!(
            rows[1].rules.iter().any(|r| r.starts_with("允许更改")),
            "{:?}",
            rows[1].rules
        );
        if std::env::var_os("LUMA_SHARE_EDIT_LAB").is_some() {
            assert_eq!(rows[1].editable(0), None);
            let mut page = Page::default();
            page.accept(0, Ok(rows));
            assert_eq!(page.current().unwrap().editable(0), Some(LEVELS[0].0));
            page.draft = Some(LEVELS[0].0);
            assert!(page.change().is_none());
            page.draft = Some(LEVELS[1].0);
            let first = page.change().unwrap();
            first.apply().unwrap();
            assert_eq!(first.apply(), Err(1306));
            page.accept(0, Ok(inspect(&root.join("Folder")).unwrap()));
            assert_eq!(page.current().unwrap().editable(0), Some(LEVELS[1].0));
            page.draft = Some(LEVELS[0].0);
            page.change().unwrap().apply().unwrap();
        }
        if std::env::var_os("LUMA_SHARE_MEMBER_LAB").is_some() {
            let reload = || inspect(&root.join("Folder")).unwrap();
            let initial = reload();
            let mut page = Page::default();
            page.accept(0, Ok(initial.clone()));
            page.picker = Some(0);
            page.accept_members(1, 0, members());
            assert!(page.candidates.is_none());
            page.accept_members(0, 0, members());
            let all = page.candidates.as_ref().unwrap().as_ref().unwrap();
            let i = all
                .iter()
                .position(|m| m.group && m.name.ends_with(r"\00LumaTest"))
                .unwrap();
            page.adding = Some(i);
            page.draft = Some(LEVELS[0].0);
            assert!(page.membership(0, 0, i, LEVELS[1].0).is_none());
            let add = page.membership(0, 0, i, LEVELS[0].0).unwrap();
            let id = page.begin_edit(&add);
            add.apply().unwrap();
            assert_eq!(add.apply(), Err(1306));
            page.accept(id, Ok(reload()));
            assert_eq!(page.rule, 1);
            assert!(page.current().unwrap().rules[1].contains("00LumaTest"));
            page.picker = Some(0);
            page.accept_members(id, 0, members());
            assert!(
                !page
                    .candidates
                    .as_ref()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .iter()
                    .any(|m| m.name.ends_with(r"\00LumaTest"))
            );
            page.choose(1);
            page.removing = true;
            let remove = page.membership(id, 0, 1, 0).unwrap();
            remove.apply().unwrap();
            assert_eq!(remove.apply(), Err(1306));
            assert_eq!(reload()[0].access, initial[0].access);
            let mut only = Page::default();
            only.accept(0, Ok(reload()));
            only.removing = true;
            only.membership(0, 0, 0, 0).unwrap().apply().unwrap();
            let empty = reload();
            assert!(empty[0].access.as_ref().unwrap().entries.is_empty());
            assert_eq!(empty[0].rules, ["空权限列表 · 拒绝访问"]);
            let original = &initial[0].access.as_ref().unwrap().entries[0][8..];
            only.accept(0, Ok(empty));
            only.picker = Some(0);
            only.accept_members(0, 0, members());
            let i = only
                .candidates
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap()
                .iter()
                .position(|m| m.sid == original)
                .unwrap();
            only.adding = Some(i);
            only.removing = false;
            only.draft = Some(LEVELS[0].0);
            only.membership(0, 0, i, LEVELS[0].0)
                .unwrap()
                .apply()
                .unwrap();
            assert_eq!(reload()[0].access, initial[0].access);
        }
        assert!(inspect(&root.with_file_name("other")).unwrap().is_empty());
    }
}
