//! 按文档顺序推进编号，多个列表共用模板时仍各自计数。
use super::{attr, child, dimension, parse, value};
use std::collections::HashMap;

#[derive(Default)]
struct Level {
    start: u32,
    format: String,
    pattern: String,
    left: f64,
    hanging: f64,
    restart: Option<usize>,
    legal: bool,
}
#[derive(Default)]
struct List {
    template: u32,
    starts: [Option<u32>; 9],
    counts: [Option<u32>; 9],
}
#[derive(Default)]
pub(super) struct Numbering {
    levels: HashMap<(u32, usize), Level>,
    overrides: HashMap<(u32, usize), Level>,
    lists: HashMap<u32, List>,
    pub(super) emitted: usize,
}
pub(super) struct Marker {
    pub(super) text: String,
    pub(super) left: f64,
    pub(super) hanging: f64,
}
fn level(n: super::Node) -> Level {
    let indent = child(n, "pPr").and_then(|v| child(v, "ind"));
    Level {
        start: value(n, "start").and_then(|x| x.parse().ok()).unwrap_or(1),
        format: value(n, "numFmt")
            .unwrap_or("decimal")
            .chars()
            .take(32)
            .collect(),
        pattern: value(n, "lvlText").unwrap_or("").chars().take(96).collect(),
        left: dimension(indent, "start", dimension(indent, "left", 0.)),
        hanging: dimension(indent, "hanging", 18.),
        restart: value(n, "lvlRestart").and_then(|s| s.parse().ok()),
        legal: super::enabled(n, "isLgl"),
    }
}
impl Numbering {
    pub(super) fn load(xml: &str) -> Self {
        let mut out = Self::default();
        let Some(doc) = parse(xml) else { return out };
        for n in doc.root_element().children().filter(|n| n.is_element()) {
            if n.has_tag_name("abstractNum") {
                let Some(id) = attr(n, "abstractNumId").and_then(|x| x.parse().ok()) else {
                    continue;
                };
                for v in n.children().filter(|x| x.has_tag_name("lvl")) {
                    if let Some(i @ 0..=8) = attr(v, "ilvl").and_then(|x| x.parse().ok()) {
                        out.levels.insert((id, i), level(v));
                    }
                }
            } else if n.has_tag_name("num") {
                let Some(id) = attr(n, "numId").and_then(|x| x.parse().ok()) else {
                    continue;
                };
                let Some(template) = value(n, "abstractNumId").and_then(|x| x.parse().ok()) else {
                    continue;
                };
                let mut list = List {
                    template,
                    ..Default::default()
                };
                for v in n.children().filter(|x| x.has_tag_name("lvlOverride")) {
                    if let Some(i @ 0..=8) = attr(v, "ilvl").and_then(|x| x.parse::<usize>().ok()) {
                        list.starts[i] = value(v, "startOverride").and_then(|s| s.parse().ok());
                        if let Some(l) = child(v, "lvl") {
                            out.overrides.insert((id, i), level(l));
                        }
                    }
                }
                out.lists.insert(id, list);
            }
        }
        out
    }
    pub(super) fn next(&mut self, id: u32, i: usize) -> Option<Marker> {
        if id == 0 || i >= 9 {
            return None;
        }
        let list = self.lists.get_mut(&id)?;
        let template = list.template;
        let get = |j| {
            self.overrides
                .get(&(id, j))
                .or_else(|| self.levels.get(&(template, j)))
        };
        let lv = get(i)?;
        list.counts[i] = Some(
            list.counts[i]
                .map(|x| x.saturating_add(1))
                .unwrap_or_else(|| list.starts[i].unwrap_or(lv.start)),
        );
        for j in i + 1..9 {
            let restart = get(j)
                .and_then(|l| l.restart)
                .filter(|&r| r <= j)
                .unwrap_or(j);
            if i < restart {
                list.counts[j] = None
            }
        }
        let text = match lv.format.as_str() {
            "none" => return None,
            "bullet" => match lv.pattern.as_str() {
                "○" | "o" | "\u{f06f}" => "○",
                "▪" | "■" | "\u{f0a7}" => "▪",
                "–" | "-" => "–",
                _ => "•",
            }
            .to_string(),
            _ => {
                let mut pat = if lv.pattern.is_empty() {
                    format!("%{}.", i + 1)
                } else {
                    lv.pattern.clone()
                };
                for j in 0..=i {
                    let token = format!("%{}", j + 1);
                    if !pat.contains(&token) {
                        continue;
                    }
                    let f = get(j)?;
                    let count = list.counts[j].or(list.starts[j]).unwrap_or(f.start);
                    pat = pat.replace(
                        &token,
                        &counter(count, if lv.legal { "decimal" } else { &f.format }),
                    );
                }
                pat
            }
        };
        self.emitted += 1;
        Some(Marker {
            text,
            left: lv.left,
            hanging: lv.hanging,
        })
    }
}
pub(super) fn counter(mut n: u32, format: &str) -> String {
    match format {
        "decimalZero" => format!("{n:02}"),
        "upperLetter" | "lowerLetter" if (1..=676).contains(&n) => {
            let base = if format == "lowerLetter" { b'a' } else { b'A' };
            char::from(base + ((n - 1) % 26) as u8)
                .to_string()
                .repeat((1 + (n - 1) / 26) as usize)
        }
        "upperRoman" | "lowerRoman" if (1..4000).contains(&n) => {
            let mut s = String::new();
            for (v, letters) in [
                (1000, "M"),
                (900, "CM"),
                (500, "D"),
                (400, "CD"),
                (100, "C"),
                (90, "XC"),
                (50, "L"),
                (40, "XL"),
                (10, "X"),
                (9, "IX"),
                (5, "V"),
                (4, "IV"),
                (1, "I"),
            ] {
                while n >= v {
                    s.push_str(letters);
                    n -= v;
                }
            }
            if format == "lowerRoman" {
                s.make_ascii_lowercase()
            }
            s
        }
        "chineseCounting" | "chineseCountingThousand" if n < 10000 => {
            let digits = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
            if n == 0 {
                return "零".into();
            }
            let mut s = String::new();
            let mut zero = false;
            for (v, unit) in [(1000, "千"), (100, "百"), (10, "十"), (1, "")] {
                let k = (n / v % 10) as usize;
                if k == 0 {
                    zero = !s.is_empty();
                    continue;
                }
                if zero {
                    s.push('零');
                    zero = false
                }
                if !(s.is_empty() && k == 1 && v == 10) {
                    s.push(digits[k])
                }
                s.push_str(unit);
            }
            s
        }
        _ => n.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels_follow_template_and_keep_instances_independent() {
        let xml = r#"<w:numbering xmlns:w="w">
          <w:abstractNum w:abstractNumId="2">
            <w:lvl w:ilvl="0"><w:numFmt w:val="upperRoman"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>
            <w:lvl w:ilvl="1"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2"/></w:lvl>
            <w:lvl w:ilvl="2"><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="(%3)"/><w:lvlRestart w:val="0"/></w:lvl>
          </w:abstractNum>
          <w:num w:numId="3"><w:abstractNumId w:val="2"/></w:num>
          <w:num w:numId="4"><w:abstractNumId w:val="2"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="9"/></w:lvlOverride></w:num>
          <w:num w:numId="5"><w:abstractNumId w:val="2"/><w:lvlOverride w:ilvl="0"><w:lvl><w:numFmt w:val="bullet"/></w:lvl></w:lvlOverride></w:num>
        </w:numbering>"#;
        let mut l = Numbering::load(xml);
        assert!(l.next(0, 0).is_none() && l.next(3, 9).is_none());
        let first = l.next(3, 0).unwrap();
        assert_eq!(
            (first.left, first.hanging, first.text.as_str()),
            (36., 18., "I.")
        );
        for (id, i, expected) in [
            (3, 1, "I.1"),
            (3, 2, "(a)"),
            (4, 0, "IX."),
            (3, 1, "I.2"),
            (3, 0, "II."),
            (3, 1, "II.1"),
            (3, 2, "(b)"),
            (4, 0, "X."),
            (5, 0, "•"),
        ] {
            assert_eq!(l.next(id, i).unwrap().text, expected);
        }
        assert_eq!(counter(1010, "chineseCountingThousand"), "一千零一十");
        assert_eq!(counter(11, "chineseCounting"), "十一");
        assert_eq!(counter(3, "decimalZero"), "03");
    }
}
