//! 文件搜索表达式。解析一次，多次匹配，只有显式正文谓词才读取文件。
use std::{io::Read, path::Path, time::SystemTime};
use windows::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
};

#[derive(Default)]
pub struct History {
    items: Vec<String>,
    cursor: usize,
    draft: String,
}
impl History {
    pub fn suggest(&self,draft:&str)->Vec<String>{
        let mut out=Vec::new();
        let query=draft.trim().to_lowercase();
        for q in self.items.iter().rev().map(String::as_str).chain(["kind:picture","kind:document","ext:pdf","date:today","date:last7days","size:>100MB","kind:video","kind:music","kind:archive","created:thismonth"]) {
            if q!=draft && q.to_lowercase().starts_with(&query) && !out.iter().any(|s|s==q){out.push(q.to_owned());}
        }
        out
    }
    pub fn push(&mut self, q: &str) {
        let q = q.trim();
        if q.is_empty() {
            return;
        }
        self.items.retain(|s| s != q);
        self.items.push(q.to_owned());
        if self.items.len() > 24 {
            self.items.remove(0);
        }
        self.cursor = self.items.len();
    }
    pub fn recall(&mut self, current: &str, back: bool) -> Option<String> {
        if self.items.is_empty() {
            return None;
        }
        if self.items.get(self.cursor).is_none_or(|s| s != current) {
            self.cursor = self.items.len();
            self.draft = current.into();
        }
        self.cursor = if back {
            self.cursor.saturating_sub(1)
        } else {
            (self.cursor + 1).min(self.items.len())
        };
        Some(self.items.get(self.cursor).unwrap_or(&self.draft).clone())
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    And,
    Or,
    Not,
    Open,
    Close,
}
fn lex(raw: &str) -> Result<Vec<Token>, &'static str> {
    if raw.len() > 4096 {
        return Err("搜索条件过长");
    }
    let mut out = Vec::new();
    let (mut word, mut quote, mut literal) = (String::new(), false, false);
    for c in raw.chars().chain([' ']) {
        if c == '"' {
            quote = !quote;
            literal = true;
            continue;
        }
        if quote || (!c.is_whitespace() && !matches!(c, '(' | ')')) {
            word.push(c);
            continue;
        }
        if !word.is_empty() {
            let t = match (word.as_str(), literal) {
                ("AND", false) => Token::And,
                ("OR", false) => Token::Or,
                ("NOT", false) => Token::Not,
                _ => Token::Word(word.to_lowercase()),
            };
            out.push(t);
            word.clear();
        }
        literal = false;
        if c == '(' {
            out.push(Token::Open);
        }
        if c == ')' {
            out.push(Token::Close);
        }
    }
    if quote {
        return Err("请补全搜索引号");
    }
    if out.len() > 96 {
        return Err("搜索条件过多");
    }
    Ok(out)
}

pub fn advanced(raw: &str) -> bool {
    let raw = raw.trim();
    raw.chars()
        .any(|c| c.is_whitespace() || matches!(c, ':' | '"' | '*' | '?' | '(' | ')'))
}

enum Node {
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Not(Box<Node>),
    Test(Field),
}
enum Field {
    Name(String),
    Ext(String),
    Path(String),
    Kind(String),
    Size(Bounds),
    Modified(Bounds),
    Created(Bounds),
    Metadata(String,String),
    Body(String),
}
type Bounds = std::ops::RangeInclusive<u64>;
type Parse<T> = Result<T, &'static str>;

pub struct Query(Node);
impl Query {
    pub fn parse(raw: &str) -> Parse<Self> {
        let tokens = lex(raw)?;
        let mut input = tokens.as_slice();
        let tree = expr(&mut input)?;
        if !input.is_empty() {
            return Err("请检查括号或逻辑运算符");
        }
        Ok(Self(tree))
    }
    #[cfg(test)]
    pub fn matches(
        &self,
        path: &Path,
        name: &str,
        size: Option<u64>,
        modified: Option<SystemTime>,
        local_file: bool,
    ) -> bool {
        self.matches_cached(path,name,size,modified,local_file,None)
    }
    fn matches_cached(&self,path:&Path,name:&str,size:Option<u64>,modified:Option<SystemTime>,local_file:bool,index:Option<&mut crate::fulltext::Lookup>)->bool{
        let mut item = Item {
            index,
            path,
            name: name.to_lowercase(),
            size,
            modified,
            local_file,
            body: None,
        };
        self.0.matches(&mut item) == Some(true)
    }
}
fn expr(input: &mut &[Token]) -> Parse<Node> {
    let mut node = term(input)?;
    while !matches!(input.first(), None | Some(Token::Close)) {
        let or = matches!(input.first(), Some(Token::Or));
        if matches!(input.first(), Some(Token::And | Token::Or)) {
            *input = &input[1..];
        }
        let right = Box::new(term(input)?);
        node = if or {
            Node::Or(Box::new(node), right)
        } else {
            Node::And(Box::new(node), right)
        };
    }
    Ok(node)
}
fn term(input: &mut &[Token]) -> Parse<Node> {
    let (token, rest) = input.split_first().ok_or("请补全搜索条件")?;
    *input = rest;
    match token {
        Token::Open => {
            let x = expr(input)?;
            if !matches!(input.first(), Some(Token::Close)) {
                return Err("请补全搜索括号");
            }
            *input = &input[1..];
            Ok(x)
        }
        Token::Not => Ok(Node::Not(Box::new(term(input)?))),
        Token::Word(s) => Ok(Node::Test(field(s)?)),
        _ => Err("请检查逻辑运算符"),
    }
}
fn field(s: &str) -> Parse<Field> {
    let Some((key, v)) = s.split_once(':') else {
        return Ok(Field::Name(s.into()));
    };
    if v.is_empty() {
        return Err("请填写属性值");
    }
    Ok(match key {
        "name" | "filename" | "名称" | "文件名" | "system.filename" => Field::Name(v.into()),
        "ext" | "扩展名" | "system.fileextension" => {
            Field::Ext(v.trim_start_matches('.').into())
        }
        "path" | "路径" | "system.itempathdisplay" => Field::Path(v.into()),
        "kind" | "种类" | "type" | "类型" | "system.kind" | "system.itemtypetext" => {
            Field::Kind(v.into())
        }
        "size" | "大小" | "system.size" => Field::Size(bounds(v, |x| size(x).map(|n| (n, n)))?),
        "date" | "modified" | "datemodified" | "修改日期" | "日期" | "system.datemodified" => {
            Field::Modified(bounds(v, date)?)
        }
        "created"|"datecreated"|"创建日期"|"system.datecreated"=>Field::Created(bounds(v,date)?),
        "author"|"作者"|"system.author"=>Field::Metadata("System.Author".into(),v.into()),
        "title"|"标题"|"system.title"=>Field::Metadata("System.Title".into(),v.into()),
        "tags"|"keywords"|"标记"|"关键词"|"system.keywords"=>Field::Metadata("System.Keywords".into(),v.into()),
        "rating"|"评分"|"system.rating"=>Field::Metadata("System.Rating".into(),v.into()),
        k if k.starts_with("system.") && k!="system.search.contents"=>{
            let prop=crate::property_columns::property_column_catalog().iter().find(|p|p.canonical_name.eq_ignore_ascii_case(k)).ok_or("未知属性列")?;
            Field::Metadata(prop.canonical_name.to_string(),v.into())
        },
        "content" | "contents" | "内容" | "正文" | "system.search.contents" => {
            Field::Body(v.into())
        }
        _ => return Err("未知搜索属性，请使用 name、ext、kind、size、date、path 或 content"),
    })
}

fn bounds(s: &str, convert: impl Fn(&str) -> Option<(u64, u64)>) -> Parse<Bounds> {
    let read = |x: &str| convert(x).ok_or("请检查大小或日期格式");
    let b = if let Some((a, z)) = s.split_once("..") {
        let lo = if a.is_empty() { 0 } else { read(a)?.0 };
        let hi = if z.is_empty() { u64::MAX } else { read(z)?.1 };
        lo..=hi
    } else if let Some(v) = s.strip_prefix(">=") {
        read(v)?.0..=u64::MAX
    } else if let Some(v) = s.strip_prefix("<=") {
        0..=read(v)?.1
    } else if let Some(v) = s.strip_prefix('>') {
        read(v)?.1.checked_add(1).ok_or("超出范围")?..=u64::MAX
    } else if let Some(v) = s.strip_prefix('<') {
        0..=read(v)?.0.checked_sub(1).ok_or("超出范围")?
    } else {
        let (lo, hi) = read(s.strip_prefix('=').unwrap_or(s))?;
        lo..=hi
    };
    if b.is_empty() {
        return Err("范围起点不能大于终点");
    }
    Ok(b)
}
fn size(s: &str) -> Option<u64> {
    let n = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let factor = match s[n..].trim() {
        "" | "b" | "字节" => 1u64,
        "k" | "kb" | "kib" => 1024,
        "m" | "mb" | "mib" => 1 << 20,
        "g" | "gb" | "gib" => 1 << 30,
        "t" | "tb" | "tib" => 1 << 40,
        _ => return None,
    };
    let (a, b) = s[..n].split_once('.').unwrap_or((&s[..n], ""));
    let whole = a.parse::<u64>().ok()?.checked_mul(factor)?;
    if b.is_empty() {
        return Some(whole);
    }
    let fraction =
        b.parse::<u128>().ok()?.checked_mul(factor as u128)? / 10u128.checked_pow(b.len() as u32)?;
    whole.checked_add(fraction.try_into().ok()?)
}

// 将本地日历日期转为从公元 1 年起的天数，按天比较而不依赖 UTC 偏移。
pub(crate) fn day(y: u64, m: u64, d: u64) -> Option<u64> {
    if !(1..=9999).contains(&y) || !(1..=12).contains(&m) {
        return None;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let months = [
        31,
        28 + u64::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if d == 0 || d > months[m as usize - 1] {
        return None;
    }
    let a = y - 1;
    Some(a * 365 + a / 4 - a / 100 + a / 400 + months[..m as usize - 1].iter().sum::<u64>() + d)
}
pub(crate) fn local(t: SystemTime) -> Option<(u64, u64, u64)> {
    let ticks = (t.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs() + 11644473600)
        .checked_mul(10000000)?;
    let ft = FILETIME {
        dwHighDateTime: (ticks >> 32) as u32,
        dwLowDateTime: ticks as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut sys = SYSTEMTIME::default();
    unsafe {
        FileTimeToSystemTime(&ft, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut sys).ok()?;
    }
    Some((sys.wYear.into(), sys.wMonth.into(), sys.wDay.into()))
}
fn date(s: &str) -> Option<(u64, u64)> {
    let (y, m, d) = local(SystemTime::now())?;
    let now = day(y, m, d)?;
    let monday = now - (now - 1) % 7;
    let value = match s {
        "今天" | "today" => now,
        "昨天" | "yesterday" => now - 1,
        "thisweek" | "本周" => return Some((monday, monday + 6)),
        "lastweek" | "上周" => return Some((monday - 7, monday - 1)),
        "thismonth" | "本月" => {
            return Some((
                day(y, m, 1)?,
                if m == 12 {
                    day(y, 12, 31)?
                } else {
                    day(y, m + 1, 1)? - 1
                },
            ));
        }
        "lastmonth"|"上月"=>return Some((if m==1{day(y-1,12,1)?}else{day(y,m-1,1)?},day(y,m,1)?-1)),
        "lastyear"|"去年"=>return Some((day(y-1,1,1)?,day(y-1,12,31)?)),
        "last7days"|"最近7天"=>return Some((now-6,now)),
        "thisyear" | "今年" => return Some((day(y, 1, 1)?, day(y, 12, 31)?)),
        _ => {
            let mut parts = s.split(['-', '/']);
            let result = day(
                parts.next()?.parse().ok()?,
                parts.next()?.parse().ok()?,
                parts.next()?.parse().ok()?,
            )?;
            if parts.next().is_some() {
                return None;
            }
            result
        }
    };
    Some((value, value))
}
fn text(value: &str, pattern: &str, exact: bool) -> bool {
    let anchored = exact || pattern.starts_with('=');
    let p = pattern
        .strip_prefix("~=")
        .or_else(|| pattern.strip_prefix(['~', '=']))
        .unwrap_or(pattern);
    if !p.contains(['*', '?']) {
        return if anchored {
            value == p
        } else {
            value.contains(p)
        };
    }
    let p: Vec<_> = p.chars().collect();
    let (mut idx, mut star) = (0, None);
    let chars: Vec<_> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if idx < p.len() && p[idx] == '*' {
            star = Some((idx, i));
            idx += 1;
        } else if idx < p.len() && (p[idx] == '?' || p[idx] == chars[i]) {
            i += 1;
            idx += 1;
        } else if let Some((j, start)) = star {
            star = Some((j, start + 1));
            idx = j + 1;
            i = start + 1;
        } else {
            return false;
        }
    }
    p[idx..].iter().all(|c| *c == '*')
}
fn kind(k: &str, ext: &str, dir: bool) -> bool {
    if dir {
        return matches!(k, "folder" | "folders" | "文件夹" | "目录");
    }
    match k {
        "file" | "文件" => true,
        "picture" | "pictures" | "image" | "图片" => matches!(
            ext,
            "jpg"
                | "jpeg"
                | "png"
                | "gif"
                | "webp"
                | "bmp"
                | "svg"
                | "ico"
                | "tif"
                | "tiff"
                | "heic"
                | "avif"
                | "raw"
        ),
        "music" | "audio" | "音频" | "音乐" => matches!(
            ext,
            "mp3" | "wav" | "flac" | "aac" | "wma" | "m4a" | "ogg" | "opus"
        ),
        "video" | "视频" => matches!(
            ext,
            "mp4" | "avi" | "mkv" | "mov" | "webm" | "wmv" | "flv" | "m4v"
        ),
        "document" | "documents" | "文档" => matches!(
            ext,
            "doc"
                | "docx"
                | "xls"
                | "xlsx"
                | "ppt"
                | "pptx"
                | "pdf"
                | "txt"
                | "md"
                | "rtf"
                | "odt"
                | "csv"
        ),
        "archive" | "压缩包" => {
            matches!(ext, "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz")
        }
        "program" | "应用程序" => matches!(ext, "exe" | "msi" | "bat" | "cmd" | "ps1"),
        _ => text(ext, k.trim_start_matches('.'), true),
    }
}

struct Item<'a> {
    index: Option<&'a mut crate::fulltext::Lookup>,
    path: &'a Path,
    name: String,
    size: Option<u64>,
    modified: Option<SystemTime>,
    local_file: bool,
    body: Option<Option<String>>,
}
impl Node {
    fn matches(&self, item: &mut Item) -> Option<bool> {
        // 不可读取的正文按未知处理，避免 NOT 将未知误判为匹配。
        match self {
            Node::And(a, b) => match a.matches(item) {
                Some(false) => Some(false),
                Some(true) => b.matches(item),
                None => b.matches(item).filter(|v| !*v),
            },
            Node::Or(a, b) => match a.matches(item) {
                Some(true) => Some(true),
                Some(false) => b.matches(item),
                None => b.matches(item).filter(|v| *v),
            },
            Node::Not(a) => a.matches(item).map(|v| !v),
            Node::Test(f) => {
                let ext = Path::new(&item.name)
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                Some(match f {
                    Field::Name(p) => text(&item.name, p, false),
                    Field::Path(p) => text(&item.path.to_string_lossy().to_lowercase(), p, false),
                    Field::Kind(k) => kind(k, ext, item.size.is_none()),
                    Field::Ext(p) => item.size.is_some() && text(ext, p, true),
                    Field::Size(b) => item.size.is_some_and(|v| b.contains(&v)),
                    Field::Modified(b) => {
                        let (y, m, d) = local(item.modified?)?;
                        b.contains(&day(y, m, d)?)
                    }
                    Field::Created(b)=>{
                        let (y,m,d)=local(item.path.symlink_metadata().ok()?.created().ok()?)?;
                        b.contains(&day(y,m,d)?)
                    }
                    Field::Metadata(key,phrase)=>{
                        if !item.local_file{return None}
                        let values=crate::property_columns::query_file_properties_for_dir(item.path.parent()?,&[item.path.to_owned()],std::slice::from_ref(key));
                        text(&values.get(item.path)?.get(key)?.to_lowercase(),phrase,false)
                    }
                    Field::Body(p) => {
                        if !item.local_file || item.size? > content_limit(ext) || item.size == Some(0) {
                            return None;
                        }
                        if let Some(found)=item.index.as_mut().and_then(|index|index.contains(item.path,p)){return Some(found)}
                        item.body
                            .get_or_insert_with(|| read_text(item.path))
                            .as_ref()?
                            .contains(p)
                    }
                })
            }
        }
    }
}
const MAX_TEXT: u64 = 2 * 1024 * 1024;
fn content_limit(ext:&str)->u64{
    match ext {
        "pdf"|"docx"|"docm"|"dotx"|"pptx"|"pptm"|"ppsx"|"xlsx"|"xlsm"|"odt"|"odp"|"ods"=>32*1024*1024,
        _=>MAX_TEXT
    }
}
pub(crate) fn read_text(path: &Path) -> Option<String> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    };
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .ok()?;
    let ext=path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let limit=content_limit(&ext);
    let m = file.metadata().ok()?;
    if !m.is_file()
        || m.len() > limit
        || m.file_attributes()
            & (FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_REPARSE_POINT.0 | 0x00440000)
            != 0
    {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > limit {
        return None;
    }
    if limit>MAX_TEXT{return file_engine::preview::searchable_document(&bytes,&ext);}
    if bytes.starts_with(&[255, 254]) || bytes.starts_with(&[254, 255]) {
        let le = bytes[0] == 255;
        if bytes.len() % 2 != 0 {
            return None;
        }
        let words = bytes[2..]
            .chunks_exact(2)
            .map(|b| {
                if le {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect::<Vec<_>>();
        return String::from_utf16(&words).ok().map(|s| s.to_lowercase());
    }
    if bytes.contains(&0) {
        return None;
    }
    Some(std::str::from_utf8(&bytes).ok()?.to_lowercase())
}
#[derive(Debug)]
pub enum Batch {
    Rows(Vec<crate::state::FileRow>),
    Status(String, bool),
}

pub fn explicit_content(query: &str) -> bool {
    let q = query.to_lowercase();
    ["content:", "contents:", "内容:", "正文:", "system.search.contents:"]
        .iter()
        .any(|key| q.contains(key))
}
pub fn parse_scope(query: &str) -> (&str, bool) {
    let q = query.trim();
    for prefix in ["scope:here ", "范围:当前 "] {
        if q.get(..prefix.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
        {
            return (q[prefix.len()..].trim(), false);
        }
    }
    (q, true)
}
pub fn roots(root: Option<std::path::PathBuf>) -> Parse<Vec<std::path::PathBuf>> {
    if let Some(ref path) = root {
        if path.is_absolute() {
            return Ok(vec![path.clone()]);
        }
        if !path.to_string_lossy().eq_ignore_ascii_case("shell:ThisPc") {
            return Err("请在文件夹或此电脑中搜索");
        }
    }
    use windows::Win32::Storage::FileSystem::GetLogicalDrives;
    let mask = unsafe { GetLogicalDrives() };
    let roots: Vec<_> = ('A'..='Z')
        .enumerate()
        .filter(|(n, d)| {
            mask & (1u32 << n) != 0 && crate::engine_worker::is_local_fixed_non_cloud_drive(*d)
        })
        .map(|(_, d)| std::path::PathBuf::from(format!("{d}:\\")))
        .collect();
    if roots.is_empty() {
        return Err("未找到可搜索的本地磁盘");
    }
    Ok(roots)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hit(q: &str, name: &str, size: u64) -> bool {
        Query::parse(q).unwrap().matches(
            Path::new(name),
            name,
            Some(size),
            Some(SystemTime::now()),
            false,
        )
    }
    #[test]
    fn advanced_filters() {
        assert!(hit("ext:pdf size:>10MB", "题目.PDF", 10 * 1024 * 1024 + 1));
        assert!(!hit("ext:pdf size:>10MB", "题目.PDF", 10 * 1024 * 1024));
        assert!(hit("System.Size:1kb..1.5kb 扩展名:.TXT", "x.txt", 1536));
        assert!(hit(
            "kind:picture datemodified:thisweek",
            "一张照片.JPG",
            100
        ));
        assert!(hit("日期:今天 类型:图片", "一张照片.jpg", 9));
        assert!(hit("名称:离散 数学", "数学复习-离散.pdf", 0));
        assert!(hit("name:~*.p?f", "数学.pdf", 0));
        assert!(!hit("*.pdf", "数学.pdf.zip", 1));
        assert!(Query::parse("kind:folder").unwrap().matches(
            Path::new("x"),
            "x",
            None,
            None,
            false
        ));
        assert_eq!(parse_scope("scope:here name:x"), ("name:x", false));
        assert!(explicit_content("System.Search.Contents:abc"));
    }
    #[test]
    fn boolean_phrase() {
        let q = r#"(ext:pdf OR ext:docx) AND NOT name:"final draft""#;
        assert!(hit(q, "final assignment.docx", 5));
        assert!(!hit(q, "final draft.pdf", 5));
        assert!(!hit(q, "final draft.jpg", 5));
        assert!(!hit("NOT content:test", "offline.txt", 10));
        assert!(hit("content:test OR ext:txt", "offline.txt", 10));
        assert!(hit(r#""OR""#, "OR.txt", 1));
    }
    #[test]
    fn reject_invalid() {
        for q in [
            "size:0..-1",
            "size:lemon",
            "date:2023-02-29",
            "name:",
            "NOT",
            "a OR",
            "(",
            ")",
            "a (b",
            r#"abc""#,
        ] {
            assert!(Query::parse(q).is_err(), "{q}");
        }
        assert!(Query::parse("date:2024-02-29..2025-03-01").is_ok());
        assert!(Query::parse(&"NOT ".repeat(200)).is_err());
    }
    #[test]
    fn history_roundtrip() {
        let mut history = History::default();
        for s in ["old", "now", "now"] {
            history.push(s);
        }
        assert_eq!(history.recall("draft", true).as_deref(), Some("now"));
        assert_eq!(history.recall("now", true).as_deref(), Some("old"));
        assert_eq!(history.recall("old", false).as_deref(), Some("now"));
        assert_eq!(history.recall("now", false).as_deref(), Some("draft"));
    }
}
pub fn paged(raw: &str, root: Option<&Path>) -> bool {
    advanced(raw) || (!raw.trim().is_empty() && root.is_some_and(|p| {
        p.is_absolute() || p.as_os_str().eq_ignore_ascii_case("shell:ThisPc")
    }))
}

#[cfg(test)]
pub fn scan(
    raw: &str,
    root: Option<std::path::PathBuf>,
    more: std::sync::mpsc::Receiver<()>,
    emit: impl FnMut(Batch),
    row: impl Fn(
        &Path,
        String,
        bool,
        bool,
        Option<u64>,
        Option<SystemTime>,
        Option<SystemTime>,
    ) -> crate::state::FileRow,
    include_hidden: bool,
    include_system: bool,
) -> Parse<()> {
    scan_after(raw, roots(root)?, more, emit, row, include_hidden, include_system, Default::default())
}

pub fn scan_after(
    raw: &str,
    sources: Vec<std::path::PathBuf>,
    more: std::sync::mpsc::Receiver<()>,
    mut emit: impl FnMut(Batch),
    row: impl Fn(
        &Path,
        String,
        bool,
        bool,
        Option<u64>,
        Option<SystemTime>,
        Option<SystemTime>,
    ) -> crate::state::FileRow,
    include_hidden: bool,
    include_system: bool,
    loaded: std::collections::HashSet<std::path::PathBuf>,
) -> Parse<()> {
    use std::os::windows::fs::MetadataExt;
    use std::sync::mpsc::TryRecvError;
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_ATTRIBUTE_SYSTEM,
    };
    let mut index=explicit_content(raw).then(crate::fulltext::Lookup::load).flatten();
    let (condition, recurse) = parse_scope(raw);
    let literal = (!advanced(raw)).then(|| raw.trim().to_lowercase());
    let query = if literal.is_none() { Some(Query::parse(condition)?) } else { None };
    let mut dirs = std::collections::VecDeque::from(sources);
    let started = std::time::Instant::now();
    let mut last = started;
    let mut found = loaded.len();
    let mut next = found.max(1).div_ceil(250) * 250;
    let mut skipped = 0u64;
    let mut rows = Vec::new();
    let cancelled = || matches!(more.try_recv(), Err(TryRecvError::Disconnected));
    while let Some(dir) = dirs.pop_front() {
        if cancelled() {
            return Ok(());
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            skipped += 1;
            continue;
        };
        for entry in entries {
            if cancelled() {
                return Ok(());
            }
            if last.elapsed().as_millis() >= 400 {
                if !rows.is_empty() {
                    emit(Batch::Rows(std::mem::take(&mut rows)));
                }
                emit(Batch::Status(format!("搜索中 · {found} 项"), false));
                last = std::time::Instant::now();
            }
            let Ok(entry) = entry else {
                skipped += 1;
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                skipped += 1;
                continue;
            };
            let attrs = meta.file_attributes();
            if (!include_hidden && attrs & FILE_ATTRIBUTE_HIDDEN.0 != 0)
                || (!include_system && attrs & FILE_ATTRIBUTE_SYSTEM.0 != 0)
            {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = meta.is_dir();
            let placeholder = attrs & (FILE_ATTRIBUTE_OFFLINE.0 | 0x00440000) != 0;
            let local = !placeholder && attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0;
            let path = entry.path();
            if recurse && is_dir && local {
                dirs.push_back(path.clone());
            }
            let size = (!is_dir).then_some(meta.len());
            let modified = meta.modified().ok();
            let hit = match &query {
                Some(q) => q.matches_cached(&path, &name, size, modified, local && !is_dir, index.as_mut()),
                None => name.to_lowercase().contains(literal.as_deref().unwrap_or_default()),
            };
            if !hit || (!loaded.is_empty() && loaded.contains(&path)) {
                continue;
            }
            if found == next {
                if !rows.is_empty() {
                    emit(Batch::Rows(std::mem::take(&mut rows)));
                }
                emit(Batch::Status(
                    format!("前 {found} 项 · Ctrl+Enter 加载更多"),
                    true,
                ));
                if more.recv().is_err() {
                    return Ok(());
                }
                next += 250;
            }
            rows.push(row(
                &dir,
                name,
                is_dir,
                placeholder,
                size,
                modified,
                meta.created().ok(),
            ));
            found += 1;
            if rows.len() == 64 {
                emit(Batch::Rows(std::mem::take(&mut rows)));
            }
        }
    }
    if !rows.is_empty() {
        emit(Batch::Rows(rows));
    }
    tracing::debug!(target:"luma_files::query",found,skipped,index_checks=index.as_ref().map_or(0,|i|i.hits),ms=started.elapsed().as_millis() as u64,"scan_done");
    let mut finish = format!("搜索完成 · {found} 项");
    if skipped > 0 {
        finish.push_str(&format!(" · 无法读取 {skipped} 项"));
    }
    if explicit_content(raw) {
        if let Some(index)=index {finish.push_str(&format!(" · 索引核对 {} 项",index.hits));}
        finish.push_str(" · 本地文本 ≤ 2 MiB，PDF / Office / ODF ≤ 32 MiB");
    }
    emit(Batch::Status(finish, false));
    Ok(())
}

#[cfg(test)]
#[test]
fn suggested_conditions_and_property_names_parse(){
    let h=History::default();
    for s in h.suggest(""){assert!(Query::parse(&s).is_ok(),"{s}");}
    for s in ["标题:预算 AND 作者:小明","created:lastmonth","System.Music.Artist:artist","System.Search.Contents:资料"]{
        assert!(Query::parse(s).is_ok(),"{s}");
    }
}
