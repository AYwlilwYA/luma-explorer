use super::usvg::roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};
pub(super) type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;
pub(super) type Links = HashMap<String, (String, String)>;
pub(super) fn entry(zip: &mut Zip, name: &str, max: usize) -> Option<Vec<u8>> {
    let f = zip.by_name(name).ok()?;
    if f.size() == 0 || f.size() > max as u64 {
        return None;
    }
    let mut v = Vec::new();
    f.take(max as u64 + 1).read_to_end(&mut v).ok()?;
    (v.len() <= max).then_some(v)
}
pub(super) fn xml(zip: &mut Zip, name: &str) -> Option<String> {
    String::from_utf8(entry(zip, name, 2 * 1024 * 1024)?).ok()
}
pub(super) fn parse(s: &str) -> Option<Document<'_>> {
    Document::parse_with_options(
        s,
        ParsingOptions {
            nodes_limit: 60000,
            ..Default::default()
        },
    )
    .ok()
}
pub(super) fn child<'a, 'b>(n: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|x| x.has_tag_name(name))
}
pub(super) fn attr<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes()
        .find(|a| a.name() == name && a.namespace().is_some())
        .map(|a| a.value())
}
pub(super) fn number(n: Node, name: &str) -> Option<f64> {
    n.attribute(name)?.parse::<i32>().ok().map(f64::from)
}
pub(super) fn resolve(base: &str, target: &str) -> Option<String> {
    if target.len() > 512 || target.contains([':', '\\', '#', '?', '%']) || target.starts_with("//")
    {
        return None;
    }
    let mut parts: Vec<_> = if target.starts_with('/') {
        vec![]
    } else {
        base.split('/').collect()
    };
    for p in target.trim_start_matches('/').split('/') {
        match p {
            "" | "." => continue,
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(p),
        }
    }
    let result = parts.join("/");
    let root = base.split('/').next()?;
    (matches!(root, "ppt" | "word") && result.split_once('/')?.0 == root).then_some(result)
}
pub(super) fn links(zip: &mut Zip, name: &str) -> Option<Links> {
    let (base, leaf) = name.rsplit_once('/')?;
    let s = xml(zip, &format!("{base}/_rels/{leaf}.rels"))?;
    let doc = parse(&s)?;
    let mut out = Links::new();
    for n in doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("Relationship"))
    {
        if n.attribute("TargetMode").is_some_and(|m| m != "Internal") {
            continue;
        }
        let Some(path) = n.attribute("Target").and_then(|p| resolve(base, p)) else {
            continue;
        };
        let kind = n.attribute("Type")?.rsplit('/').next()?;
        let id = n.attribute("Id")?;
        if out.insert(id.into(), (kind.into(), path)).is_some() {
            return None;
        }
    }
    Some(out)
}
