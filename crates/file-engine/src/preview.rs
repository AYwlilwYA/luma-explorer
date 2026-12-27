use crate::operations::Target;
use crate::{Browser, Error, Request};
use calamine::Reader;
use image::ImageEncoder;
use pdfium_render::prelude::*;
use quick_xml::events::Event;
use resvg::{tiny_skia, usvg};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, OnceLock};

pub fn preview_unavailable_hint(extension: &str) -> &'static str {
    match extension.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "psd" | "psb" => "此文档没有可读取的合并画面或内嵌缩略图。请在 Photoshop 中启用最大兼容性后另存。",
        "pdf" => "当前未部署 PDF 预览组件（preview-runtime/pdfium.dll）。",
        "heic" | "heif" | "heics" | "heifs" | "hif" | "avif" =>
            "系统图像解码器无法预览此文件。请检查 HEIF 或 AVIF 图像扩展及相应视频解码器。",
        ext if raw_extension(ext) =>
            "系统无法解码此 RAW 文件，也没有可用的内嵌预览。请检查相机型号与 RAW 图像扩展。",
        "doc" | "dot" | "ppt" | "pps" | "pot" | "xls" | "xlt" =>
            "此旧版 Office 文件没有可读取的静态预览。请使用兼容的办公软件打开。",
        _ => "文件没有可用的静态预览，或当前系统缺少所需的解码器。",
    }
}

fn raw_extension(extension: &str) -> bool {
    matches!(extension, "raw" | "dng" | "cr2" | "cr3" | "crw" | "nef" | "nrw" | "arw"
        | "srf" | "sr2" | "raf" | "orf" | "rw2" | "pef" | "rwl" | "srw" | "3fr" | "erf" | "x3f")
}

#[path = "preview_images.rs"]
mod images;
#[path = "preview_photoshop.rs"]
mod photoshop;
#[path = "preview_ooxml.rs"]
mod ooxml;
#[path = "preview_word.rs"]
mod word;
#[path = "preview_slides.rs"]
mod slides;
#[path = "preview_office.rs"]
mod office;
pub use office::{is_office_document, registered_document_format, registered_document_safe, registered_preview_png};

const MAX_EDGE: u32 = 2048;
const MAX_INPUT: usize = 32 * 1024 * 1024;
const MAX_SVG: usize = 2 * 1024 * 1024;
const MAX_TEXT: usize = 256 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct PreviewOptions {
    pub max_edge: u32,
    pub pdf_page: u16,
}

impl Default for PreviewOptions {
    fn default() -> Self {
        Self {
            max_edge: 1280,
            pdf_page: 0,
        }
    }
}

#[derive(Debug)]
pub enum Preview {
    Png {
        width: u32,
        height: u32,
        bytes: Vec<u8>,
        embedded_thumbnail: bool,
        pdf_page_count: Option<u32>,
    },
    Text {
        text: String,
        truncated: bool,
    },
    Table {
        sheet: String,
        sheet_index: u16,
        sheet_count: u32,
        rows: Vec<Vec<String>>,
        truncated: bool,
    },
    Archive {
        entries: Vec<ArchiveEntry>,
        total_entries: usize,
    },
    Media {
        mime_type: &'static str,
        size: u64,
    },
}

#[derive(Debug)]
pub struct ArchiveEntry {
    pub name: String,
    pub size: u64,
    pub directory: bool,
}

impl Browser {
    pub fn preview(
        &self,
        target: Target,
        options: PreviewOptions,
    ) -> Result<Request<Preview>, Error> {
        if !(1..=MAX_EDGE).contains(&options.max_edge) {
            return Err(Error::InvalidInput);
        }
        self.submit_preview(move |cancel| {
            let (path, file) = target.open_preview()?;
            let extension = path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if let Some(mime_type) = media_type(&extension) {
                return Ok(Preview::Media {
                    mime_type,
                    size: file.metadata()?.len(),
                });
            }
            if matches!(extension.as_str(), "psd" | "psb") {
                return photoshop::preview(std::io::BufReader::new(file), options.max_edge, cancel);
            }
            let limit = match extension.as_str() {
                "svg" => MAX_SVG,
                ext if images::supports(ext) => 96 * 1024 * 1024,
                ext if office::supports(ext) => MAX_INPUT,
                "pdf" | "png" | "jpg" | "jpeg" | "jpe" | "webp" | "gif" | "ico" | "bmp" | "tif"
                | "tiff" | "zip" | "cbz" | "jar" => MAX_INPUT,
                "txt" | "log" | "md" | "csv" | "tsv" | "json" | "xml" | "html" | "htm" | "css"
                | "rs" | "toml" | "yaml" | "yml" | "ini" | "js" | "ts" | "py" | "ps1" => MAX_TEXT,
                _ => return Err(Error::Unsupported),
            };
            let mut data = Vec::new();
            file.take(limit as u64 + 1).read_to_end(&mut data)?;
            if cancel.load(Relaxed) {
                return Err(Error::Cancelled);
            }
            if limit == MAX_TEXT {
                return text_preview(data);
            }
            if data.len() > limit {
                return Err(Error::PreviewTooLarge);
            }
            match extension.as_str() {
                "svg" => svg_preview(&data, options.max_edge),
                "pdf" => pdf_preview(&data, options),
                "tif" | "tiff" => images::tiff_page(&data, options.max_edge, options.pdf_page, cancel),
                "zip" | "cbz" | "jar" => archive_preview(&data),
                ext if images::supports(ext) => images::preview(&data, ext, options.max_edge, cancel),
                ext if office::supports(ext) => office::preview_page(&data, ext, options.max_edge, options.pdf_page,cancel),
                _ => raster_preview(&data, &extension, options.max_edge),
            }
        })
    }

    pub fn preview_media_range(
        &self,
        target: Target,
        offset: u64,
        length: u32,
    ) -> Result<Request<Vec<u8>>, Error> {
        if !(1..=4 * 1024 * 1024).contains(&length) {
            return Err(Error::InvalidInput);
        }
        self.submit("preview_media_range", move |_| {
            let (path, mut file) = target.open_preview()?;
            let extension = path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if media_type(&extension).is_none() {
                return Err(Error::Unsupported);
            }
            if offset > file.metadata()?.len() {
                return Err(Error::InvalidInput);
            }
            file.seek(SeekFrom::Start(offset))?;
            let mut bytes = Vec::new();
            file.take(u64::from(length)).read_to_end(&mut bytes)?;
            Ok(bytes)
        })
    }
}

fn media_type(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        _ => return None,
    })
}

fn open_zip(data: &[u8]) -> Result<zip::ZipArchive<Cursor<&[u8]>>, Error> {
    zip::ZipArchive::new(Cursor::new(data)).map_err(|_| Error::InvalidRecord)
}

fn archive_preview(data: &[u8]) -> Result<Preview, Error> {
    let mut zip = open_zip(data)?;
    let total_entries = zip.len();
    let mut entries = Vec::with_capacity(total_entries.min(256));
    for index in 0..total_entries.min(256) {
        let item = zip.by_index_raw(index).map_err(|_| Error::InvalidRecord)?;
        entries.push(ArchiveEntry {
            name: crate::archive::zip_member_name(item.name_raw(), &[]).chars().take(1024).collect(),
            size: item.size(),
            directory: item.is_dir(),
        });
    }
    Ok(Preview::Archive {
        entries,
        total_entries,
    })
}

fn document_preview(data: &[u8], extension: &str) -> Result<Preview, Error> {
    let mut zip = open_zip(data)?;
    let entries: Vec<String> = match extension {
        "docx" | "docm" => vec!["word/document.xml".into()],
        "pptx" | "pptm" => {
            let mut slides: Vec<_> = zip
                .file_names()
                .filter_map(|name| {
                    let slide: u32 = name
                        .strip_prefix("ppt/slides/slide")?
                        .strip_suffix(".xml")?
                        .parse()
                        .ok()?;
                    Some((slide, name.to_owned()))
                })
                .collect();
            slides.sort_unstable_by_key(|slide| slide.0);
            slides.into_iter().map(|(_, name)| name).collect()
        }
        _ => vec!["content.xml".into()],
    };
    if entries.is_empty() {
        return Err(Error::InvalidRecord);
    }
    let mut text = String::new();
    let mut budget = MAX_SVG;
    let mut truncated = entries.len() > 16;
    for name in entries.iter().take(16) {
        let entry = zip.by_name(name).map_err(|_| Error::InvalidRecord)?;
        if entry.size() > budget as u64 {
            truncated = true;
            break;
        }
        let mut xml = Vec::new();
        entry.take(budget as u64 + 1).read_to_end(&mut xml)?;
        if xml.len() > budget {
            return Err(Error::PreviewTooLarge);
        }
        budget -= xml.len();
        if append_document_text(&xml, &mut text)? {
            truncated = true;
            break;
        }
    }
    if text.is_empty() && truncated {
        return Err(Error::PreviewTooLarge);
    }
    Ok(Preview::Text { text, truncated })
}

fn append_document_text(xml: &[u8], text: &mut String) -> Result<bool, Error> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut depth = 0_usize;
    let mut text_depth = None;
    loop {
        match reader.read_event().map_err(|_| Error::InvalidRecord)? {
            Event::Start(tag) => {
                depth += 1;
                if text_depth.is_none() && matches!(tag.local_name().as_ref(), b"p" | b"t" | b"h") {
                    text_depth = Some(depth);
                }
            }
            Event::End(tag) => {
                if text_depth == Some(depth) {
                    text_depth = None;
                }
                depth = depth.saturating_sub(1);
                if matches!(tag.local_name().as_ref(), b"p" | b"h") && !text.ends_with('\n') {
                    text.push('\n');
                }
            }
            Event::Text(value) if text_depth.is_some() => {
                let value = value.xml_content().map_err(|_| Error::InvalidRecord)?;
                if text.len() + value.len() > MAX_TEXT {
                    return Ok(true);
                }
                text.push_str(&value);
            }
            Event::GeneralRef(value) if text_depth.is_some() => {
                if let Some(ch) = value.resolve_char_ref().map_err(|_| Error::InvalidRecord)? {
                    text.push(ch);
                } else if let Some(entity) = quick_xml::escape::resolve_predefined_entity(
                    &value.decode().map_err(|_| Error::InvalidRecord)?,
                ) {
                    text.push_str(entity);
                }
            }
            Event::Eof => return Ok(false),
            _ => {}
        }
        if text.len() >= MAX_TEXT {
            return Ok(true);
        }
    }
}

fn visible_sheet(sheets:&[calamine::Sheet],index:u16)->Result<(String,u32),Error>{
    let available=sheets.iter().filter(|s|s.typ==calamine::SheetType::WorkSheet && s.visible==calamine::SheetVisible::Visible);
    let count=available.clone().count();
    let sheet=available.into_iter().nth(index as usize).ok_or(Error::InvalidInput)?;
    Ok((sheet.name.clone(),count as u32))
}

fn spreadsheet_preview(data: &[u8], extension: &str, sheet_index:u16) -> Result<Preview, Error> {
    let mut zip = open_zip(data)?;
    let mut decoded_size = 0_u64;
    for index in 0..zip.len() {
        decoded_size = decoded_size.saturating_add(
            zip.by_index_raw(index)
                .map_err(|_| Error::InvalidRecord)?
                .size(),
        );
        if decoded_size > MAX_INPUT as u64 {
            return Err(Error::PreviewTooLarge);
        }
    }
    drop(zip);
    if extension == "xlsb" {
        let mut workbook: calamine::Xlsb<_> =
            calamine::open_workbook_from_rs(Cursor::new(data)).map_err(|_| Error::InvalidRecord)?;
        let (sheet,sheet_count)=visible_sheet(workbook.sheets_metadata(),sheet_index)?;
        let mut reader = workbook
            .worksheet_cells_reader(&sheet)
            .map_err(|_| Error::InvalidRecord)?;
        collect_sheet(sheet, sheet_index,sheet_count, || {
            reader.next_cell().map_err(|_| Error::InvalidRecord)
        })
    } else {
        let mut workbook: calamine::Xlsx<_> =
            calamine::open_workbook_from_rs(Cursor::new(data)).map_err(|_| Error::InvalidRecord)?;
        let (sheet,sheet_count)=visible_sheet(workbook.sheets_metadata(),sheet_index)?;
        let mut reader = workbook
            .worksheet_cells_reader(&sheet)
            .map_err(|_| Error::InvalidRecord)?;
        collect_sheet(sheet, sheet_index,sheet_count, || {
            reader.next_cell().map_err(|_| Error::InvalidRecord)
        })
    }
}

fn collect_sheet<'a>(
    sheet: String,
    sheet_index:u16,
    sheet_count:u32,
    mut next: impl FnMut() -> Result<Option<calamine::Cell<calamine::DataRef<'a>>>, Error>,
) -> Result<Preview, Error> {
    let mut rows = vec![vec![String::new(); 40]; 100];
    let (mut height, mut width) = (0, 0);
    let mut truncated = false;
    for index in 0..40_000 {
        let Some(cell) = next()? else { break };
        let (row, column) = cell.get_position();
        if row >= 100 || index == 39_999 {
            truncated = true;
            break;
        }
        if column >= 40 {
            truncated = true;
            continue;
        }
        let (row, column) = (row as usize, column as usize);
        height = height.max(row + 1);
        width = width.max(column + 1);
        let value = calamine::Data::from(cell.get_value().clone()).to_string();
        rows[row][column] = if value.len() > 1024 {
            truncated = true;
            let boundary = value
                .char_indices()
                .map(|(offset, _)| offset)
                .take_while(|offset| *offset <= 1024)
                .last()
                .unwrap_or(0);
            value[..boundary].to_owned()
        } else {
            value
        };
    }
    rows.truncate(height);
    for row in &mut rows {
        row.truncate(width);
    }
    Ok(Preview::Table {
        sheet,
        sheet_index,
        sheet_count,
        rows,
        truncated,
    })
}

fn text_preview(mut data: Vec<u8>) -> Result<Preview, Error> {
    let truncated = data.len() > MAX_TEXT;
    data.truncate(MAX_TEXT);
    let text = if data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]) {
        let little_endian = data[0] == 0xff;
        let mut chunks = data[2..].chunks_exact(2);
        let mut units: Vec<u16> = chunks
            .by_ref()
            .map(|chunk| {
                let bytes = [chunk[0], chunk[1]];
                if little_endian {
                    u16::from_le_bytes(bytes)
                } else {
                    u16::from_be_bytes(bytes)
                }
            })
            .collect();
        if !chunks.remainder().is_empty() && !truncated {
            return Err(Error::InvalidRecord);
        }
        if truncated
            && units
                .last()
                .is_some_and(|unit| (0xd800..=0xdbff).contains(unit))
        {
            units.pop();
        }
        String::from_utf16(&units).map_err(|_| Error::InvalidRecord)?
    } else {
        let bytes = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data);
        match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(error) if truncated && error.error_len().is_none() => {
                String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned()
            }
            Err(_) => return Err(Error::InvalidRecord),
        }
    };
    if text.contains('\0') {
        return Err(Error::InvalidRecord);
    }
    Ok(Preview::Text { text, truncated })
}

fn raster_preview(data: &[u8], extension: &str, edge: u32) -> Result<Preview, Error> {
    let format = image::ImageFormat::from_extension(extension).ok_or(Error::Unsupported)?;
    let (width, height) = image::ImageReader::with_format(Cursor::new(data), format)
        .into_dimensions()
        .map_err(|_| Error::InvalidRecord)?;
    if width.max(height) > 16_384 || u64::from(width) * u64::from(height) > 64_000_000 {
        return Err(Error::PreviewTooLarge);
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|error| match error {
        image::ImageError::Limits(_) => Error::PreviewTooLarge,
        _ => Error::InvalidRecord,
    })?;
    let image = if image.width().max(image.height()) > edge {
        image.thumbnail(edge, edge)
    } else {
        image
    };
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    encode_rgba(&rgba, width, height)
}

fn encode_rgba(rgba: &[u8], width: u32, height: u32) -> Result<Preview, Error> {
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|_| Error::InvalidRecord)?;
    Ok(Preview::Png {
        width,
        height,
        bytes,
        embedded_thumbnail: false,
        pdf_page_count: None,
    })
}

fn svg_preview(data: &[u8], edge: u32) -> Result<Preview, Error> {
    render_svg(data, edge, None)
}

fn render_svg(data: &[u8], edge:u32, pictures:Option<Vec<Arc<Vec<u8>>>>)->Result<Preview, Error>{
    let office = pictures.is_some();
    let start = std::time::Instant::now();
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    if data.starts_with(&[0x1f, 0x8b]) {
        return Err(Error::Unsupported);
    }
    let fonts = FONTS.get_or_init(|| {
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_system_fonts();
        Arc::new(fonts)
    });
    let options = usvg::Options {
        fontdb: fonts.clone(),
        image_rendering: if office { usvg::ImageRendering::Smooth } else { Default::default() },
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(move |name, _| {
                let i=name.strip_prefix("slide-")?.parse::<usize>().ok()?;
                Some(usvg::ImageKind::PNG(pictures.as_ref()?.get(i)?.clone()))
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(data, &options).map_err(|_| Error::InvalidRecord)?;
    let parsed = start.elapsed();
    let original = tree.size();
    let scale = (edge as f32 / original.width().max(original.height())).min(1.0);
    let width = (original.width() * scale).ceil().max(1.0) as u32;
    let height = (original.height() * scale).ceil().max(1.0) as u32;
    let mut pixmap =
        tiny_skia::Pixmap::new(width.min(edge), height.min(edge)).ok_or(Error::PreviewTooLarge)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let painted = start.elapsed();
    // 文档页有不透明底色，可直接编码。透明图仍需还原预乘通道。
    let bytes = if office && pixmap.data().chunks_exact(4).all(|p| p[3] == 255) {
        use image::codecs::png::{CompressionType, FilterType, PngEncoder};
        let mut encoded = Vec::new();
        PngEncoder::new_with_quality(&mut encoded, CompressionType::Fast, FilterType::Sub)
            .write_image(pixmap.data(), pixmap.width(), pixmap.height(), image::ExtendedColorType::Rgba8)
            .map_err(|_| Error::InvalidRecord)?;
        encoded
    } else {
        pixmap.encode_png().map_err(|_| Error::InvalidRecord)?
    };
    if office {
        tracing::debug!(target:"file_engine::preview::page",width,height,parse_ms=parsed.as_millis() as u64,paint_ms=(painted-parsed).as_millis() as u64,encode_ms=(start.elapsed()-painted).as_millis() as u64,"raster");
    }
    Ok(Preview::Png {
        width: pixmap.width(),
        height: pixmap.height(),
        bytes,
        embedded_thumbnail: false,
        pdf_page_count: None,
    })
}

fn pdf_runtime() -> Result<&'static Pdfium, Error> {
    static PDFIUM: OnceLock<Option<Pdfium>> = OnceLock::new();
    let pdfium = PDFIUM
        .get_or_init(|| {
            let executable = std::env::current_exe().ok()?;
            let library = executable
                .parent()?
                .join("preview-runtime")
                .join("pdfium.dll");
            Pdfium::bind_to_library(library).ok().map(Pdfium::new)
        })
        .as_ref()
        .ok_or(Error::PreviewUnavailable)?;
    Ok(pdfium)
}

/// 用现有解码器提取可搜索正文。截断或损坏按未知处理，避免 NOT 误匹配。
pub fn searchable_document(data:&[u8],ext:&str)->Option<String>{
    if data.len()>MAX_INPUT{return None}
    let mut text=String::new();
    if ext=="pdf" {
        let document=pdf_runtime().ok()?.load_pdf_from_byte_slice(data,None).ok()?;
        if document.pages().len()>512{return None;}
        for page in document.pages().iter(){
            let content=page.text().ok()?.all();
            if content.len()+text.len()>MAX_SVG{return None}
            text.push_str(&content);
            text.push(' ');
        }
    } else {
        let mut zip=open_zip(data).ok()?;
        let mut budget=MAX_INPUT;
        if zip.len()>10000{return None}
        for i in 0..zip.len(){
            let entry=zip.by_index(i).ok()?;
            let n=entry.name();
            let include=match ext{
                "docx"|"docm"|"dotx"=>n=="word/document.xml"||n.starts_with("word/header")||n.starts_with("word/footer")||n=="word/footnotes.xml",
                "pptx"|"pptm"|"ppsx"=>n.starts_with("ppt/slides/slide")||n.starts_with("ppt/notesSlides/notesSlide"),
                "xlsx"|"xlsm"=>n=="xl/sharedStrings.xml"||n.starts_with("xl/worksheets/sheet"),
                "odt"|"odp"|"ods"=>n=="content.xml",
                _=>return None,
            };
            if !include||!n.ends_with(".xml"){continue}
            if entry.size()>budget as u64{return None}
            let mut xml=Vec::new();
            entry.take(budget as u64+1).read_to_end(&mut xml).ok()?;
            budget=budget.checked_sub(xml.len())?;
            if append_document_text(&xml,&mut text).ok()?{return None}
            text.push(' ');
        }
    }
    (!text.trim().is_empty()).then(||text.to_lowercase())
}

#[cfg(test)]
#[test]
fn document_text_matches_late_office_pages(){
    use std::io::Write;
    let mut z=zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 1..=20 {
        z.start_file(format!("ppt/slides/slide{i}.xml"),zip::write::SimpleFileOptions::default()).unwrap();
        write!(z,"<p><t>Test &amp; 第{i}页</t></p>").unwrap();
    }
    let data=z.finish().unwrap().into_inner();
    assert!(searchable_document(&data,"pptx").unwrap().contains("test & 第20页"));
    assert!(searchable_document(&data,"docx").is_none());
    assert!(searchable_document(b"broken","xlsx").is_none());
}

fn pdf_preview(data:&[u8],options:PreviewOptions)->Result<Preview,Error>{
    let pdfium=pdf_runtime()?;
    let document = pdfium
        .load_pdf_from_byte_slice(data, None)
        .map_err(|_| Error::InvalidRecord)?;
    let pages = document.pages();
    let page = pages
        .get(i32::from(options.pdf_page))
        .map_err(|_| Error::InvalidInput)?;
    let edge = options.max_edge as i32;
    let config = PdfRenderConfig::new()
        .set_target_width(edge)
        .set_maximum_width(edge)
        .set_maximum_height(edge);
    let bitmap = page
        .render_with_config(&config)
        .map_err(|_| Error::InvalidRecord)?;
    let width = bitmap.width() as u32;
    let height = bitmap.height() as u32;
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            &bitmap.as_rgba_bytes(),
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|_| Error::InvalidRecord)?;
    Ok(Preview::Png {
        width,
        height,
        bytes,
        embedded_thumbnail: false,
        pdf_page_count: Some(pages.len() as u32),
    })
}
