//! 按当前预览页选择页眉页脚。只解释页码域，其他域仅显示文档已有的结果。

use super::*;

struct Page<'a> {
    number: u32,
    total: u16,
    format: &'a str,
}

impl Page<'_> {
    fn field(&self, instruction: &str) -> Option<String> {
        let mut parts = instruction.split_whitespace();
        let name = parts.next()?;
        let (number, mut format) = if name.eq_ignore_ascii_case("PAGE") {
            (self.number, self.format)
        } else if name.eq_ignore_ascii_case("NUMPAGES") || name.eq_ignore_ascii_case("SECTIONPAGES")
        {
            (u32::from(self.total), "decimal")
        } else {
            return None;
        };
        while let Some(token) = parts.next() {
            if token == r"\*" {
                format = match parts.next()? {
                    "ROMAN" => "upperRoman",
                    "roman" => "lowerRoman",
                    "ALPHABETIC" => "upperLetter",
                    "alphabetic" => "lowerLetter",
                    "Arabic" | "ARABIC" => "decimal",
                    _ => format,
                };
            }
        }
        Some(numbering::counter(number, format))
    }
}

#[derive(Default)]
struct Field {
    instruction: String,
    result: bool,
    replaced: bool,
}

fn paragraph(
    s: &mut Sheet,
    p: Node,
    base: Font,
    page: &Page,
    styles: &HashMap<&str, Node>,
    zip: &mut Zip,
    rels: &Links,
) -> Option<()> {
    let pr = child(p, "pPr");
    let style = pr
        .and_then(|v| value(v, "pStyle"))
        .and_then(|id| styles.get(id))
        .copied();
    let align = pr
        .and_then(|v| value(v, "jc"))
        .or_else(|| {
            style
                .and_then(|v| child(v, "pPr"))
                .and_then(|v| value(v, "jc"))
        })
        .unwrap_or("");
    let font = style.map_or(base, |v| base.apply(v));
    let mut run = font;
    let mut line = Line::default();
    let mut fields = Vec::<Field>::new();
    let mut hidden = false;
    let start = s.y;
    let mut pending = vec![(p, false)];
    while let Some((t, end)) = pending.pop() {
        if s.page != 0 || s.cancel.load(Relaxed) {
            return None;
        }
        if end {
            if t.has_tag_name("r") {
                hidden = false;
                run = font;
            }
            continue;
        }
        if t.has_tag_name("del") {
            continue;
        }
        if t.has_tag_name("r") {
            run = font.apply(t);
            hidden = child(t, "rPr").is_some_and(|v| enabled(v, "vanish"));
            pending.push((t, true));
        }
        if !t.has_tag_name("drawing")
            && !(t.has_tag_name("fldSimple")
                && attr(t, "instr").and_then(|i| page.field(i)).is_some())
        {
            pending.extend(
                t.children()
                    .rev()
                    .filter(|v| v.is_element())
                    .map(|n| (n, false)),
            );
        }
        let name = t.tag_name().name();
        let mut computed = None;
        let mut replacing = false;
        match name {
            "fldChar" => match attr(t, "fldCharType") {
                Some("begin") => {
                    if fields.len() >= 16 {
                        return None;
                    }
                    fields.push(Field::default());
                }
                Some("separate") => {
                    if let Some(f) = fields.last_mut() {
                        f.result = true;
                        computed = page.field(&f.instruction);
                        f.replaced = computed.is_some();
                        replacing = f.replaced;
                    }
                }
                Some("end") => {
                    if let Some(f) = fields.pop()
                        && !f.result
                    {
                        computed = page.field(&f.instruction);
                    }
                }
                _ => {}
            },
            "instrText" => {
                if let Some(f) = fields.last_mut() {
                    if f.instruction.len() < 512 {
                        f.instruction.push_str(t.text().unwrap_or(""));
                    }
                    continue;
                }
            }
            _ => {}
        }
        if hidden
            || fields
                .iter()
                .take(fields.len().saturating_sub(usize::from(replacing)))
                .any(|f| !f.result || f.replaced)
        {
            continue;
        }
        match name {
            "fldSimple" => {
                computed = page.field(attr(t, "instr").unwrap_or(""));
            }
            "br" | "cr" => {
                line.height = line.height.max(run.size * 1.38);
                line.flush(s, align, 0.)?;
            }
            "drawing" => {
                line.flush(s, align, 0.)?;
                s.picture(t, zip, rels)?;
            }
            _ => {}
        }
        let text = match name {
            "t" => t.text().unwrap_or(""),
            "tab" => "    ",
            _ => computed.as_deref().unwrap_or(""),
        };
        if !text.is_empty() {
            wrap(text, run, s.width, &mut line, |l| l.flush(s, align, 0.))?;
        }
    }
    if s.y == start && line.height == 0. {
        line.height = font.size * 1.38;
    }
    line.flush(s, align, 0.)
}

pub(super) fn draw(
    s: &mut Sheet,
    zip: &mut Zip,
    rels: &Links,
    sect: Node,
    h: f64,
    total: u16,
    base: Font,
    styles: &HashMap<&str, Node>,
) {
    let numbering = child(sect, "pgNumType");
    let first = numbering
        .and_then(|n| attr(n, "start"))
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(1);
    let page = Page {
        number: u32::from(first) + u32::from(s.target),
        total,
        format: numbering.and_then(|n| attr(n, "fmt")).unwrap_or("decimal"),
    };
    let variant = if s.target == 0 && enabled(sect, "titlePg") {
        "first"
    } else if page.number % 2 == 0
        && rels
            .values()
            .find(|(k, _)| k == "settings")
            .and_then(|(_, path)| xml(zip, path))
            .is_some_and(|x| {
                parse(&x).is_some_and(|d| enabled(d.root_element(), "evenAndOddHeaders"))
            })
    {
        "even"
    } else {
        "default"
    };
    for (kind, tag, root, available) in [
        ("header", "headerReference", "hdr", s.top),
        ("footer", "footerReference", "ftr", h - s.end),
    ] {
        if s.cancel.load(Relaxed) || available < 7. {
            continue;
        }
        let Some((_, path)) = sect
            .children()
            .find(|n| n.has_tag_name(tag) && attr(*n, "type") == Some(variant))
            .and_then(|n| attr(n, "id"))
            .and_then(|id| rels.get(id))
            .filter(|(k, _)| k == kind)
        else {
            continue;
        };
        let Some(source) = xml(zip, path) else {
            continue;
        };
        let Some(doc) = parse(&source) else { continue };
        if !doc.root_element().has_tag_name(root) {
            continue;
        }
        let links = links(zip, path).unwrap_or_default();
        let mut band = Sheet {
            target: 0,
            page: 0,
            top: 0.,
            end: available,
            left: s.left,
            width: s.width,
            y: 0.,
            svg: String::new(),
            images: s.images.clone(),
            budget: s.budget,
            pixels: s.pixels,
            cancel: s.cancel,
            painted: false,
        };
        let ok = doc
            .root_element()
            .descendants()
            .filter(|v| {
                matches!(v.tag_name().name(), "p" | "tbl")
                    && v.ancestors().skip(1).all(|a| {
                        matches!(
                            a.tag_name().name(),
                            "" | "hdr" | "ftr" | "sdt" | "sdtContent" | "ins"
                        )
                    })
            })
            .try_for_each(|n| {
                if band.page != 0 || s.cancel.load(Relaxed) {
                    return None;
                }
                match n.tag_name().name() {
                    "p" => paragraph(&mut band, n, base, &page, styles, zip, &links),
                    "tbl" => table(&mut band, n, base),
                    _ => Some(()),
                }
            });
        if ok.is_none()
            || !band.painted
            || band.page != 0
            || band.svg.len() + s.svg.len() > super::super::MAX_SVG
        {
            continue;
        }
        let inset =
            dimension(child(sect, "pgMar"), kind, 36.).clamp(0., (available - band.y).max(0.));
        let y = if kind == "header" {
            inset
        } else {
            h - inset - band.y
        };
        let _ = write!(s.svg, r#"<g transform="translate(0 {y})">{}</g>"#, band.svg);
        s.images = band.images;
        s.pixels = band.pixels;
        s.budget = band.budget;
        s.painted = true;
        tracing::debug!(target:"file_engine::preview::word",kind,variant,page=s.target,"margin");
    }
}
