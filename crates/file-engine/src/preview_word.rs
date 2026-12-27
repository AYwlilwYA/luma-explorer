//! 静态流式分页，读取正文、页眉页脚和内部位图关系。
use super::{Error, Preview, Relaxed, ooxml::*, open_zip, raster_preview, usvg::roxmltree::Node};
use std::{
    collections::HashMap,
    fmt::Write,
    sync::{Arc, atomic::AtomicBool},
};

#[path = "preview_numbering.rs"]
mod numbering;
#[path = "preview_word_margins.rs"]
mod margins;

fn value<'a>(n: Node<'a, '_>, key: &str) -> Option<&'a str> {
    attr(child(n, key)?, "val")
}
fn dimension(n: Option<Node>, key: &str, default: f64) -> f64 {
    n.and_then(|v| attr(v, key))
        .and_then(|s| s.parse::<i32>().ok())
        .map(|x| x as f64 / 20.)
        .unwrap_or(default)
}
fn color(s: &str) -> Option<&str> {
    (s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).then_some(s)
}
fn enabled(n: Node, key: &str) -> bool {
    child(n, key).is_some() && !matches!(value(n, key), Some("false" | "off" | "0"))
}

#[derive(Clone, Copy)]
struct Font<'a> {
    size: f64,
    bold: bool,
    italic: bool,
    ink: &'a str,
}
impl<'a> Font<'a> {
    fn apply(mut self, n: Node<'a, '_>) -> Self {
        if let Some(r) = child(n, "rPr") {
            if let Some(size) = value(r, "sz").and_then(|s| s.parse::<u16>().ok()) {
                self.size = (size as f64 / 2.).clamp(5., 110.)
            }
            if let Some(c) = value(r, "color").and_then(color) {
                self.ink = c
            }
            if child(r, "b").is_some() {
                self.bold = enabled(r, "b")
            }
            if child(r, "i").is_some() {
                self.italic = enabled(r, "i")
            }
        }
        self
    }
}
struct Sheet<'a> {
    target: u16,
    page: u16,
    top: f64,
    end: f64,
    y: f64,
    left: f64,
    width: f64,
    svg: String,
    images: Vec<Arc<Vec<u8>>>,
    budget: usize,
    pixels: u64,
    cancel: &'a AtomicBool,
    painted: bool,
}
impl Sheet<'_> {
    fn next(&mut self) -> Option<()> {
        self.page = self.page.checked_add(1)?;
        self.y = self.top;
        Some(())
    }
    fn reserve(&mut self, h: f64) -> Option<bool> {
        if self.cancel.load(Relaxed) || self.svg.len() > super::MAX_SVG || h > self.end - self.top {
            return None;
        }
        if self.y + h > self.end {
            self.next()?
        }
        Some(self.page == self.target)
    }
    fn picture(&mut self, n: Node, zip: &mut Zip, rels: &Links) -> Option<()> {
        let Some(id) = n
            .descendants()
            .find(|v| v.has_tag_name("blip"))
            .and_then(|v| attr(v, "embed"))
        else {
            return Some(());
        };
        let Some((_, path)) = rels
            .get(id)
            .filter(|(t, p)| t == "image" && p.starts_with("word/media/"))
        else {
            return Some(());
        };
        let e = n.descendants().find(|v| v.has_tag_name("extent"))?;
        let (w, h) = (number(e, "cx")? / 12700., number(e, "cy")? / 12700.);
        if w <= 0. || h <= 0. {
            return None;
        }
        let scale = (self.width / w).min((self.end - self.top) / h).min(1.);
        let (w, h) = (w * scale, h * scale);
        if self.reserve(h)? {
            let ext = path.rsplit('.').next()?.to_ascii_lowercase();
            if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp")
                || self.images.len() >= 24
                || self.pixels == 0
            {
                return None;
            }
            let buf = entry(zip, path, self.budget.min(8 << 20))?;
            self.budget -= buf.len();
            let Preview::Png {
                bytes,
                width,
                height,
                ..
            } = raster_preview(&buf, &ext, 1440.min((self.pixels as f64).sqrt() as u32)).ok()?
            else {
                return None;
            };
            self.pixels = self.pixels.saturating_sub(width as u64 * height as u64);
            write!(
                self.svg,
                r#"<image x="{}" y="{}" width="{w}" height="{h}" xlink:href="slide-{}"/>"#,
                self.left,
                self.y,
                self.images.len()
            )
            .ok()?;
            self.images.push(Arc::new(bytes));
        }
        self.painted = true;
        self.y += h;
        Some(())
    }
}
#[derive(Default)]
struct Line {
    right: f64,
    width: f64,
    height: f64,
    svg: String,
}
impl Line {
    fn append(&mut self, s: &str, font: Font, w: f64) -> Option<()> {
        let size = font.size;
        self.height = self.height.max(size * 1.38);
        let text = s
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        write!(self.svg,r##"<text x="{}" y="{}" font-size="{size}" fill="#{}" font-weight="{}" font-style="{}">{text}</text>"##,self.width,size*1.06,font.ink,if font.bold{700}else{400},if font.italic{"italic"}else{"normal"}).ok()?;
        self.width += w;
        Some(())
    }
    fn place(&self, s: &mut String, x: f64, y: f64) -> Option<()> {
        write!(s, r#"<g transform="translate({x} {y})">{}</g>"#, self.svg).ok()
    }
    fn flush(&mut self, s: &mut Sheet, align: &str, indent: f64) -> Option<()> {
        if self.height == 0. {
            return Some(());
        }
        let gap = (s.width - indent - self.width - self.right).max(0.);
        let x = s.left
            + indent
            + match align {
                "right" | "end" => gap,
                "center" => gap / 2.,
                _ => 0.,
            };
        if s.reserve(self.height)? {
            self.place(&mut s.svg, x, s.y)?
        }
        s.painted |= !self.svg.is_empty();
        s.y += self.height;
        *self = Self {
            right: self.right,
            ..Default::default()
        };
        Some(())
    }
}
fn wrap(
    text: &str,
    font: Font,
    width: f64,
    line: &mut Line,
    mut emit: impl FnMut(&mut Line) -> Option<()>,
) -> Option<()> {
    let mut start = 0;
    let mut w = 0.;
    let mut word_start = None;
    for (i, c) in text.char_indices() {
        if c.is_ascii_alphanumeric() {
            word_start.get_or_insert((i, w));
        } else {
            word_start = None;
        }
        let step = font.size
            * match c {
                ' ' => 0.32,
                'i' | 'l' | '.' | ',' => 0.29,
                'A'..='Z' | 'm' | 'w' => 0.74,
                _ if c.is_ascii() => 0.56,
                _ => 1.,
            };
        if line.width + w + step > width && line.width + w > 0. {
            // 英文尽量整词换行，超长单词才逐字拆开。
            let (end, used) = word_start
                .filter(|(pos, _)| *pos > start || line.width > 0.)
                .unwrap_or((i, w));
            if start < end {
                line.append(&text[start..end], font, used)?
            }
            emit(line)?;
            start = end;
            w -= used;
            word_start = None;
            if w + step > width && start < i {
                line.append(&text[start..i], font, w)?;
                emit(line)?;
                start = i;
                w = 0.;
            }
        }
        w += step;
    }
    if start < text.len() {
        line.append(&text[start..], font, w)?
    }
    Some(())
}
fn table(s: &mut Sheet, n: Node, font: Font) -> Option<()> {
    for row in n.children().filter(|v| v.has_tag_name("tr")) {
        let cells: Vec<_> = row.children().filter(|v| v.has_tag_name("tc")).collect();
        if cells.is_empty() {
            continue;
        }
        let widths: Vec<_> = cells
            .iter()
            .map(|c| dimension(child(*c, "tcPr").and_then(|pr| child(pr, "tcW")), "w", 1.).max(1.))
            .collect();
        let total = widths.iter().sum::<f64>();
        let mut layout = Vec::new();
        let mut h: f64 = 20.;
        for (c, w) in cells.into_iter().zip(widths) {
            let w = w * s.width / total;
            if w < 14. {
                return None;
            }
            let fill = child(c, "tcPr")
                .and_then(|pr| child(pr, "shd"))
                .and_then(|v| attr(v, "fill"))
                .and_then(color)
                .unwrap_or("FFFFFF");
            let mut line = Line::default();
            let mut lines = Vec::new();
            for p in c.children().filter(|v| v.has_tag_name("p")) {
                for r in p.descendants().filter(|v| {
                    v.has_tag_name("r") && !v.ancestors().any(|a| a.has_tag_name("del"))
                }) {
                    if child(r, "rPr").is_some_and(|v| enabled(v, "vanish")) {
                        continue;
                    }
                    for t in r.children().filter(|v| v.has_tag_name("t")) {
                        wrap(
                            t.text().unwrap_or_default(),
                            font.apply(r),
                            w - 8.,
                            &mut line,
                            |l| {
                                if lines.len() >= 256 || s.cancel.load(Relaxed) {
                                    return None;
                                }
                                lines.push(std::mem::take(l));
                                Some(())
                            },
                        )?;
                        if lines.len() > 256 {
                            return None;
                        }
                    }
                }
                lines.push(std::mem::take(&mut line));
            }
            h = h.max(lines.iter().map(|l| l.height).sum::<f64>() + 8.);
            layout.push((w, fill, lines));
        }
        if s.reserve(h)? {
            let mut x = s.left;
            for (w, fill, lines) in layout {
                write!(s.svg,r##"<rect x="{x}" y="{}" width="{w}" height="{h}" fill="#{fill}" stroke="#9CAAC0" stroke-width="0.6"/>"##,s.y).ok()?;
                let mut y = s.y + 4.;
                for line in lines {
                    line.place(&mut s.svg, x + 4., y)?;
                    y += line.height
                }
                x += w;
            }
        }
        s.painted = true;
        s.y += h;
    }
    Some(())
}
fn render(data: &[u8], edge: u32, page: u16, cancel: &AtomicBool) -> Option<Preview> {
    let mut zip = open_zip(data).ok()?;
    let body_xml = xml(&mut zip, "word/document.xml")?;
    let doc = parse(&body_xml)?;
    if !doc.root_element().has_tag_name("document") {
        return None;
    }
    let body = child(doc.root_element(), "body")?;
    let sect = child(body, "sectPr");
    let size = sect.and_then(|v| child(v, "pgSz"));
    let margins = sect.and_then(|v| child(v, "pgMar"));
    let w = dimension(size, "w", 595.);
    let h = dimension(size, "h", 842.);
    let left = dimension(margins, "left", 72.).max(0.);
    let top = dimension(margins, "top", 72.).max(0.);
    let width = w - left - dimension(margins, "right", 72.).max(0.);
    let end = h - dimension(margins, "bottom", 72.).max(0.);
    if width < 64. || end - top < 64. || w > 3200. || h > 3200. {
        return None;
    }
    let rels = links(&mut zip, "word/document.xml").unwrap_or_default();
    let numbering_part = rels
        .values()
        .find(|(kind, _)| kind == "numbering")
        .map(|(_, path)| path.as_str())
        .unwrap_or("word/numbering.xml");
    let mut numbering =
        numbering::Numbering::load(&xml(&mut zip, numbering_part).unwrap_or_default());
    let styles_xml = xml(&mut zip, "word/styles.xml").unwrap_or_default();
    let styles_doc = parse(&styles_xml);
    let mut styles = HashMap::new();
    let mut base = Font {
        size: 11.,
        bold: false,
        italic: false,
        ink: "151A24",
    };
    if let Some(st) = &styles_doc {
        for style in st
            .root_element()
            .children()
            .filter(|v| v.has_tag_name("style"))
        {
            if let Some(id) = attr(style, "styleId") {
                styles.insert(id, style);
                if id == "Normal" {
                    base = base.apply(style)
                }
            }
        }
    }
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{}" height="{}" viewBox="0 0 {w} {h}" font-family="Microsoft YaHei, SimSun, Arial" xml:space="preserve"><rect width="{w}" height="{h}" fill="white"/>"#,
        w * 3.,
        h * 3.
    );
    let mut s = Sheet {
        target: page,
        page: 0,
        top,
        end,
        left,
        width,
        y: top,
        svg,
        images: vec![],
        budget: 16 << 20,
        pixels: 12000000,
        cancel,
        painted: false,
    };
    for n in body.children().filter(|v| v.is_element()) {
        if cancel.load(Relaxed) {
            return None;
        }
        if n.has_tag_name("tbl") {
            table(&mut s, n, base)?;
            continue;
        }
        if !n.has_tag_name("p") {
            continue;
        }
        let props = child(n, "pPr");
        let id = props.and_then(|p| value(p, "pStyle")).unwrap_or("");
        let style = styles.get(id).copied();
        let mut font = base;
        if id == "Title" || id.starts_with("Heading") {
            font.bold = true;
            font.size = match id {
                "Title" => 26.,
                "Heading1" => 20.,
                "Heading2" => 16.,
                _ => 14.,
            };
            font.ink = "234975"
        }
        if let Some(v) = style {
            font = font.apply(v)
        }
        let prop = |name: &str| {
            props.and_then(|v| child(v, name)).or_else(|| {
                style
                    .and_then(|v| child(v, "pPr"))
                    .and_then(|v| child(v, name))
            })
        };
        let align = prop("jc").and_then(|v| attr(v, "val")).unwrap_or("");
        let marker = prop("numPr").and_then(|pr| {
            let id = value(pr, "numId")?.parse().ok()?;
            let level = value(pr, "ilvl").unwrap_or("0").parse().ok()?;
            numbering.next(id, level)
        });
        let ind = prop("ind");
        let left = dimension(
            ind,
            "start",
            dimension(ind, "left", marker.as_ref().map_or(0., |m| m.left)),
        );
        let hanging = dimension(ind, "hanging", marker.as_ref().map_or(0., |m| m.hanging)).max(0.);
        let right = dimension(ind, "end", dimension(ind, "right", 0.)).clamp(0., width * 0.5);
        let mut indent = left.clamp(0., (width - right) * 0.75);
        let first = dimension(ind, "firstLine", 0.).max(0.);
        if props.is_some_and(|v| enabled(v, "pageBreakBefore")) && s.y > top {
            s.next()?
        }
        s.y += dimension(prop("spacing"), "before", 0.).clamp(0., 80.);
        let mut line = Line {
            right,
            ..Default::default()
        };
        // 首行偏移只参与首行布局，续行自动回到正文起点。
        if let Some(marker) = marker {
            let label_width = marker
                .text
                .chars()
                .map(|c| if c.is_ascii() { 0.63 } else { 1. })
                .sum::<f64>()
                * font.size;
            let gap = hanging.max(label_width + font.size * 0.45);
            if gap > (width - right) * 0.75 {
                return None;
            }
            indent = indent.max(gap);
            line.width = -gap;
            line.append(&marker.text, font, gap)?;
        } else {
            line.width = (first - hanging).clamp(-indent, (width - indent - right) * 0.75);
        }
        let mut empty = line.svg.is_empty();
        for r in n
            .descendants()
            .filter(|v| v.has_tag_name("r") && !v.ancestors().any(|a| a.has_tag_name("del")))
        {
            let f = font.apply(r);
            if child(r, "rPr").is_some_and(|v| enabled(v, "vanish")) {
                continue;
            }
            for t in r.children().filter(|v| v.is_element()) {
                match t.tag_name().name() {
                    "t" | "tab" => {
                        empty = false;
                        let text = if t.has_tag_name("tab") {
                            "    "
                        } else {
                            t.text().unwrap_or_default()
                        };
                        wrap(text, f, width - indent - right, &mut line, |l| {
                            l.flush(&mut s, align, indent)
                        })?
                    }
                    "br" | "cr" => {
                        empty = false;
                        let page_break = attr(t, "type") == Some("page");
                        if !page_break {
                            line.height = line.height.max(f.size * 1.38)
                        }
                        line.flush(&mut s, align, indent)?;
                        if page_break {
                            s.next()?
                        }
                    }
                    "drawing" => {
                        empty = false;
                        line.flush(&mut s, align, indent)?;
                        s.picture(t, &mut zip, &rels)?
                    }
                    _ => {}
                }
            }
        }
        if empty {
            line.height = font.size * 1.38
        }
        line.flush(&mut s, align, indent)?;
        if s.y > top {
            s.y += dimension(prop("spacing"), "after", 4.).clamp(0., 80.)
        }
    }
    if page > s.page || s.svg.len() > super::MAX_SVG || cancel.load(Relaxed) {
        return None;
    }
    let total = s.page.checked_add(1)?;
    if let Some(section) = sect
        && !body.descendants().any(|n| n.has_tag_name("sectPr") && n != section)
    {
        margins::draw(&mut s, &mut zip, &rels, section, h, total, base, &styles);
    }
    if !s.painted || cancel.load(Relaxed) || s.svg.len() > super::MAX_SVG {
        return None;
    }
    s.svg.push_str("</svg>");
    tracing::debug!(target:"file_engine::preview::word",page,total,markers=numbering.emitted,images=s.images.len(),"layout");
    let mut image = super::render_svg(s.svg.as_bytes(), edge, Some(s.images)).ok()?;
    if let Preview::Png { pdf_page_count, .. } = &mut image {
        *pdf_page_count = Some(u32::from(total))
    }
    Some(image)
}
pub(super) fn preview(
    data: &[u8],
    edge: u32,
    page: u16,
    cancel: &AtomicBool,
) -> Result<Preview, Error> {
    if cancel.load(Relaxed) {
        return Err(Error::Cancelled);
    }
    let result = render(data, edge, page, cancel);
    if cancel.load(Relaxed) {
        return Err(Error::Cancelled);
    }
    result.ok_or(Error::PreviewUnavailable)
}
