//! 只读取包内静态页面，不加载脚本、链接、OLE 或音视频。
use super::{Error, Preview, open_zip, raster_preview, usvg};
use std::{
    collections::HashMap,
    fmt::Write,
    io::{Cursor, Read},
    sync::Arc,
};
use usvg::roxmltree::{Document, Node, ParsingOptions};

type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;
type Links = HashMap<String, (String, String)>;
fn entry(zip: &mut Zip, name: &str, max: usize) -> Option<Vec<u8>> {
    let f = zip.by_name(name).ok()?;
    if f.size() == 0 || f.size() > max as u64 {
        return None;
    }
    let mut v = Vec::new();
    f.take(max as u64 + 1).read_to_end(&mut v).ok()?;
    (v.len() <= max).then_some(v)
}
fn xml(zip: &mut Zip, name: &str) -> Option<String> {
    String::from_utf8(entry(zip, name, 2 * 1024 * 1024)?).ok()
}
fn parse(s: &str) -> Option<Document<'_>> {
    Document::parse_with_options(
        s,
        ParsingOptions {
            nodes_limit: 60000,
            ..Default::default()
        },
    )
    .ok()
}
fn child<'a, 'b>(n: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|x| x.has_tag_name(name))
}
fn attr<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes()
        .find(|a| a.name() == name && a.namespace().is_some())
        .map(|a| a.value())
}
fn number(n: Node, name: &str) -> Option<f64> {
    n.attribute(name)?.parse::<i32>().ok().map(f64::from)
}
fn resolve(base: &str, target: &str) -> Option<String> {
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
    result.starts_with("ppt/").then_some(result)
}
fn links(zip: &mut Zip, name: &str) -> Option<Links> {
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
fn related(map: &Links, kind: &str) -> Option<String> {
    map.values()
        .find(|(k, _)| k == kind)
        .map(|(_, v)| v.clone())
}
fn hex(s: &str) -> Option<&str> {
    (s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).then_some(s)
}
fn palette(theme: Option<&str>) -> HashMap<String, String> {
    let mut colors = HashMap::new();
    if let Some(doc) = theme.and_then(parse)
        && let Some(scheme) = doc.descendants().find(|n| n.has_tag_name("clrScheme"))
    {
        for n in scheme.children().filter(Node::is_element) {
            if let Some(c) = n.first_element_child()
                && let Some(rgb) = c
                    .attribute("lastClr")
                    .or_else(|| c.attribute("val"))
                    .and_then(hex)
            {
                colors.insert(n.tag_name().name().to_owned(), rgb.to_owned());
            }
        }
    }
    colors
}
type Palette = HashMap<String, String>;
fn paint(n: Node, colors: &Palette) -> Option<String> {
    let fill = child(n, "solidFill")?.first_element_child()?;
    let val = fill.attribute("val")?;
    let s = if fill.has_tag_name("srgbClr") {
        hex(val)?
    } else if fill.has_tag_name("schemeClr") {
        let key = match val {
            "tx1" => "dk1",
            "bg1" => "lt1",
            "tx2" => "dk2",
            "bg2" => "lt2",
            v => v,
        };
        colors.get(key).map(String::as_str).or(match key {
            "dk1" => Some("151B25"),
            "lt1" => Some("FFFFFF"),
            "accent1" => Some("4472C4"),
            _ => None,
        })?
    } else {
        return None;
    };
    Some(format!("#{s}"))
}
#[derive(Clone, Copy)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rot: f64,
}
fn frame(n: Node) -> Option<Frame> {
    let t = child(n, "xfrm").or_else(|| child(n, "spPr").and_then(|p| child(p, "xfrm")))?;
    let off = child(t, "off")?;
    let ext = child(t, "ext")?;
    let f = Frame {
        x: number(off, "x")? / 12700.,
        y: number(off, "y")? / 12700.,
        w: number(ext, "cx")? / 12700.,
        h: number(ext, "cy")? / 12700.,
        rot: number(t, "rot").unwrap_or_default() / 60000.,
    };
    (f.w > 0. && f.h > 0.).then_some(f)
}
fn placeholder<'a>(n: Node<'a, '_>) -> Option<(&'a str, &'a str)> {
    let ph = child(child(child(n, "nvSpPr")?, "nvPr")?, "ph")?;
    Some((
        ph.attribute("idx").unwrap_or("0"),
        ph.attribute("type").unwrap_or("body"),
    ))
}
fn inherited(n: Node, layout: Option<&Document>) -> Option<Frame> {
    let (idx, kind) = placeholder(n)?;
    let doc = layout?;
    doc.descendants()
        .filter(|p| p.has_tag_name("sp"))
        .find(|p| {
            placeholder(*p).is_some_and(|(i, k)| {
                i == idx && (idx != "0" || k == kind || k.ends_with("Title") && kind == "title")
            })
        })
        .and_then(frame)
}
fn text_block(n: Node, f: Frame, colors: &Palette, default: &str) -> String {
    let Some(body) = child(n, "txBody") else {
        return String::new();
    };
    let title = placeholder(n).is_some_and(|(_, kind)| matches!(kind, "title" | "ctrTitle"));
    let props = child(body, "bodyPr");
    let inset = |key, d| {
        props
            .and_then(|p| number(p, key))
            .map_or(d, |v| (v / 12700.).max(0.))
    };
    let left = inset("lIns", 7.2);
    let top = inset("tIns", 3.6);
    let width = (f.w - left - inset("rIns", 7.2)).max(1.);
    let mut result = String::new();
    let mut y = 0.;
    let mut remaining = 8192usize;
    for para in body.children().filter(|p| p.has_tag_name("p")).take(128) {
        let ppr = child(para, "pPr");
        let style = para
            .children()
            .find_map(|p| child(p, "rPr"))
            .or_else(|| ppr.and_then(|p| child(p, "defRPr")));
        let size = style
            .and_then(|s| number(s, "sz"))
            .map_or(if title { 32. } else { 18. }, |v| {
                (v / 100.).clamp(4., 180.)
            });
        let weight = if style.is_some_and(|v| v.attribute("b") == Some("1")) {
            "bold"
        } else {
            "normal"
        };
        let color = style
            .and_then(|v| paint(v, colors))
            .unwrap_or_else(|| default.into());
        let (x, anchor) = match ppr.and_then(|p| p.attribute("algn")) {
            Some("ctr") => (left + width / 2., "middle"),
            Some("r") => (left + width, "end"),
            _ => (left, "start"),
        };
        let mut lines = vec![String::new()];
        let mut used = 0.;
        for run in para.children().filter(Node::is_element) {
            if run.has_tag_name("br") {
                lines.push(String::new());
                used = 0.;
                continue;
            }
            let Some(text) = child(run, "t").and_then(|v| v.text()) else {
                continue;
            };
            for ch in text.chars().take(remaining) {
                remaining -= 1;
                let advance = size * if ch.is_ascii() { 0.53 } else { 1. };
                if (used > 0. && used + advance > width) || ch == '\n' {
                    lines.push(String::new());
                    used = 0.;
                }
                if ch != '\n' {
                    lines.last_mut().unwrap().push(ch);
                    used += advance;
                }
            }
        }
        for line in lines {
            if !line.is_empty() {
                let line = quick_xml::escape::escape(line.as_str());
                let baseline = y + size;
                let _ = write!(
                    result,
                    r#"<text x="{x}" y="{baseline}" font-size="{size}" font-weight="{weight}" fill="{color}" text-anchor="{anchor}">{line}</text>"#
                );
            }
            y += size * 1.18;
            if y >= f.h {
                break;
            }
        }
        if y >= f.h || remaining == 0 {
            break;
        }
    }
    let shift = match props.and_then(|p| p.attribute("anchor")) {
        Some("ctr") => ((f.h - y) / 2.).max(0.),
        Some("b") => (f.h - y - top).max(0.),
        _ => top,
    };
    if result.is_empty() {
        result
    } else {
        format!(r#"<g transform="translate(0 {shift})">{result}</g>"#)
    }
}

// 子组坐标先按 chOff/chExt 映射，再继承外层的变换。
fn layers<'a, 'b>(
    tree: Node<'a, 'b>,
    parent: &str,
    depth: u8,
    out: &mut Vec<(Node<'a, 'b>, String)>,
) -> Option<()> {
    if depth > 8 {
        return None;
    }
    for n in tree.children().filter(Node::is_element) {
        if matches!(n.tag_name().name(), "nvGrpSpPr" | "grpSpPr" | "extLst") {
            continue;
        }
        if n.has_tag_name("grpSp") {
            let Some(tr) = child(n, "grpSpPr").and_then(|v| child(v, "xfrm")) else {
                continue;
            };
            let (Some(off), Some(ext), Some(start), Some(size)) = (
                child(tr, "off"),
                child(tr, "ext"),
                child(tr, "chOff"),
                child(tr, "chExt"),
            ) else {
                continue;
            };
            let x = number(off, "x")? / 12700.;
            let y = number(off, "y")? / 12700.;
            let width = number(ext, "cx")?;
            let height = number(ext, "cy")?;
            let sx = width / number(size, "cx")?;
            let sy = height / number(size, "cy")?;
            if !(0.001..=1000.).contains(&sx) || !(0.001..=1000.).contains(&sy) {
                continue;
            }
            let rotate = number(tr, "rot").unwrap_or_default() / 60000.;
            let transform = format!(
                "{parent}translate({x} {y}) rotate({rotate} {} {}) scale({sx} {sy}) translate({} {}) ",
                width / 25400.,
                height / 25400.,
                -number(start, "x")? / 12700.,
                -number(start, "y")? / 12700.
            );
            layers(n, &transform, depth + 1, out)?;
        } else {
            if out.len() >= 512 {
                return None;
            }
            out.push((n, parent.to_owned()));
        }
    }
    Some(())
}

fn table(n: Node, f: Frame, colors: &Palette, idx: usize) -> Option<String> {
    let grid = child(child(n, "graphic")?, "graphicData").and_then(|g| child(g, "tbl"))?;
    let cols: Vec<_> = child(grid, "tblGrid")?
        .children()
        .filter(|c| c.has_tag_name("gridCol"))
        .map(|c| number(c, "w").unwrap_or(1.).max(1.))
        .collect();
    let rows: Vec<_> = grid.children().filter(|r| r.has_tag_name("tr")).collect();
    if cols.is_empty() || rows.is_empty() || cols.len().saturating_mul(rows.len()) > 512 {
        return None;
    }
    let sx = f.w / cols.iter().sum::<f64>();
    let sy = f.h
        / rows
            .iter()
            .map(|r| number(*r, "h").unwrap_or(1.).max(1.))
            .sum::<f64>();
    let mut result = String::new();
    let mut y = 0.;
    for (i, row) in rows.into_iter().enumerate() {
        let h = number(row, "h").unwrap_or(1.).max(1.) * sy;
        let mut x = 0.;
        for (j, cell) in row
            .children()
            .filter(|c| c.has_tag_name("tc"))
            .take(cols.len())
            .enumerate()
        {
            let w = cols[j] * sx;
            let fill = child(cell, "tcPr")
                .and_then(|p| paint(p, colors))
                .unwrap_or_else(|| {
                    if i == 0 {
                        "#E0E9F4".into()
                    } else {
                        "#FFFFFF".into()
                    }
                });
            let label = text_block(
                cell,
                Frame {
                    x,
                    y,
                    w,
                    h,
                    rot: 0.,
                },
                colors,
                "#151B25",
            );
            let _ = write!(
                result,
                r##"<g transform="translate({x} {y})"><rect width="{w}" height="{h}" fill="{fill}" stroke="#94A3B8" stroke-width="0.6"/><clipPath id="t{idx}_{i}_{j}"><rect width="{w}" height="{h}"/></clipPath><g clip-path="url(#t{idx}_{i}_{j})">{label}</g></g>"##
            );
            if result.len() > super::MAX_SVG {
                return None;
            }
            x += w;
        }
        y += h;
    }
    Some(result)
}

fn render(
    data: &[u8],
    edge: u32,
    page: u16,
    cancel: &std::sync::atomic::AtomicBool,
) -> Option<Preview> {
    let mut zip = open_zip(data).ok()?;
    let pres = xml(&mut zip, "ppt/presentation.xml")?;
    let doc = parse(&pres)?;
    let root = doc.root_element();
    let list = child(root, "sldIdLst")?;
    let ids: Vec<_> = list
        .children()
        .filter(|x| x.has_tag_name("sldId"))
        .collect();
    let total = u32::try_from(ids.len()).ok()?;
    let id = attr(*ids.get(page as usize)?, "id")?;
    let rel = links(&mut zip, "ppt/presentation.xml")?;
    let (kind, path) = rel.get(id)?;
    if kind != "slide" || !path.starts_with("ppt/slides/") {
        return None;
    }
    let dim = child(root, "sldSz")?;
    let w = number(dim, "cx")? / 12700.;
    let h = number(dim, "cy")? / 12700.;
    if !(36.0..=5000.).contains(&w) || !(36.0..=5000.).contains(&h) {
        return None;
    }
    let source = xml(&mut zip, path)?;
    let slide = parse(&source)?;
    let content = child(slide.root_element(), "cSld")?;
    let tree = child(content, "spTree")?;
    let rel = links(&mut zip, path).unwrap_or_default();
    let layout_path = related(&rel, "slideLayout");
    let master_path = layout_path
        .as_ref()
        .and_then(|p| links(&mut zip, p))
        .and_then(|r| related(&r, "slideMaster"));
    let theme_path = master_path
        .as_ref()
        .and_then(|p| links(&mut zip, p))
        .and_then(|r| related(&r, "theme"));
    let theme = xml(
        &mut zip,
        theme_path.as_deref().unwrap_or("ppt/theme/theme1.xml"),
    );
    let colors = palette(theme.as_deref());
    let layout_xml = layout_path.as_ref().and_then(|p| xml(&mut zip, p));
    let layout = layout_xml.as_deref().and_then(parse);
    let master_xml = master_path.as_ref().and_then(|p| xml(&mut zip, p));
    let master = master_xml.as_deref().and_then(parse);
    let bg = [
        Some(content),
        layout
            .as_ref()
            .and_then(|x| child(x.root_element(), "cSld")),
        master
            .as_ref()
            .and_then(|x| child(x.root_element(), "cSld")),
    ]
    .into_iter()
    .flatten()
    .find_map(|n| paint(child(child(n, "bg")?, "bgPr")?, &colors))
    .unwrap_or_else(|| "#FFFFFF".into());
    let scale = f64::from(edge) / w.max(h);
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{}" height="{}" viewBox="0 0 {w} {h}" font-family="Microsoft YaHei, SimSun, Arial" xml:space="preserve"><rect width="{w}" height="{h}" fill="{bg}"/>"#,
        w * scale,
        h * scale
    );
    let mut pictures = Vec::new();
    let mut budget = 16 * 1024 * 1024usize;
    let mut shapes = 0;
    let mut missing = 0;
    let mut nodes = Vec::new();
    layers(tree, "", 0, &mut nodes)?;
    let mut pixels = 12_000_000u64;
    for (n, transform) in nodes {
        if cancel.load(super::Relaxed) {
            return None;
        }
        let Some(f) = frame(n)
            .or_else(|| inherited(n, layout.as_ref()))
            .or_else(|| inherited(n, master.as_ref()))
        else {
            missing += 1;
            continue;
        };
        let Frame { x, y, w, h, rot } = f;
        let mut layer = String::new();
        if n.has_tag_name("pic") {
            let src = child(n, "blipFill")
                .and_then(|b| child(b, "blip"))
                .and_then(|b| attr(b, "embed"))
                .and_then(|id| rel.get(id))
                .filter(|(kind, path)| kind == "image" && path.starts_with("ppt/media/"));
            let Some((_, src)) = src else {
                missing += 1;
                continue;
            };
            let ext = src.rsplit('.').next()?.to_ascii_lowercase();
            if pictures.len() >= 24
                || !matches!(ext.as_str(), "jpeg" | "jpg" | "png" | "bmp" | "webp")
            {
                missing += 1;
                continue;
            }
            let Some(bytes) = entry(&mut zip, src, budget.min(8 * 1024 * 1024)) else {
                missing += 1;
                continue;
            };
            budget -= bytes.len();
            let limit = (pixels as f64).sqrt() as u32;
            if limit == 0 {
                missing += 1;
                continue;
            }
            let Ok(Preview::Png {
                bytes,
                width,
                height,
                ..
            }) = raster_preview(&bytes, &ext, edge.min(1440).min(limit))
            else {
                missing += 1;
                continue;
            };
            pixels = pixels.saturating_sub(u64::from(width) * u64::from(height));
            let key = pictures.len();
            pictures.push(Arc::new(bytes));
            let _ = write!(
                layer,
                r#"<image width="{w}" height="{h}" xlink:href="slide-{key}" preserveAspectRatio="none"/>"#
            );
        } else if n.has_tag_name("graphicFrame") {
            layer = table(n, f, &colors, shapes).unwrap_or_default();
        } else if n.has_tag_name("sp") {
            let props = child(n, "spPr")?;
            let fill = paint(props, &colors).unwrap_or_else(|| "none".into());
            let stroke = child(props, "ln")
                .and_then(|v| paint(v, &colors))
                .unwrap_or_else(|| "none".into());
            if fill != "none" || stroke != "none" {
                let geometry = child(props, "prstGeom").and_then(|v| v.attribute("prst"));
                if geometry == Some("ellipse") {
                    let _ = write!(
                        layer,
                        r#"<ellipse cx="{0}" cy="{1}" rx="{0}" ry="{1}" fill="{fill}" stroke="{stroke}"/>"#,
                        w / 2.,
                        h / 2.
                    );
                } else {
                    let rx = if geometry == Some("roundRect") {
                        w.min(h) / 8.
                    } else {
                        0.
                    };
                    let _ = write!(
                        layer,
                        r#"<rect width="{w}" height="{h}" rx="{rx}" fill="{fill}" stroke="{stroke}"/>"#
                    );
                }
            }
            let background = if fill == "none" { &bg } else { &fill };
            let rgb = u32::from_str_radix(&background[1..], 16).ok()?;
            let light = ((rgb >> 16) * 299 + ((rgb >> 8) & 255) * 587 + (rgb & 255) * 114) > 135000;
            layer.push_str(&text_block(
                n,
                f,
                &colors,
                if light { "#171A21" } else { "#FFFFFF" },
            ));
        }
        if layer.is_empty() {
            missing += 1;
            continue;
        }
        let _ = write!(
            svg,
            r#"<g transform="{transform}translate({x} {y}) rotate({rot} {} {})"><clipPath id="clip{shapes}"><rect width="{w}" height="{h}"/></clipPath><g clip-path="url(#clip{shapes})">{layer}</g></g>"#,
            w / 2.,
            h / 2.
        );
        shapes += 1;
        if shapes > 512 || svg.len() > super::MAX_SVG {
            return None;
        }
    }
    if shapes == 0 && (missing>0 || total<=1) {
        return None;
    }
    svg.push_str("</svg>");
    let mut image = super::render_svg(svg.as_bytes(), edge, Some(pictures)).ok()?;
    if let Preview::Png { pdf_page_count, .. } = &mut image {
        *pdf_page_count = Some(total);
    }
    tracing::debug!(target:"file_engine::preview::slides",page,total,shapes,missing,"slide");
    Some(image)
}

pub(super) fn preview(
    data: &[u8],
    edge: u32,
    page: u16,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Preview, Error> {
    let result = render(data, edge, page, cancel);
    if cancel.load(super::Relaxed) {
        return Err(Error::Cancelled);
    }
    result.ok_or(Error::PreviewUnavailable)
}
