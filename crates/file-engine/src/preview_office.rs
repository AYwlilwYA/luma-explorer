//! 读取办公文档保存的静态缩略图，缺图时保留正文与表格预览。
use super::{Error, Preview, document_preview, open_zip, raster_preview, spreadsheet_preview};
use std::io::Read;
use windows::Win32::System::Com::StructuredStorage::{
    CreateILockBytesOnHGlobal, IStorage, StgOpenStorageOnILockBytes,
};
use windows::Win32::System::Com::{STGM_READ, STGM_SHARE_EXCLUSIVE};
use windows::core::w;

const COVER_LIMIT: usize = 4 * 1024 * 1024;

fn family(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "doc" | "dot" | "ppt" | "pps" | "pot" | "xls" | "xlt" => "legacy",
        "docx" | "docm" | "dotx" | "dotm" => "docx",
        "pptx" | "pptm" | "ppsx" | "ppsm" | "potx" | "potm" => "pptx",
        "xlsx" | "xlsm" | "xltx" | "xltm" => "xlsx",
        "xlsb" => "xlsb",
        "odt" | "odp" | "ods" | "ott" | "otp" | "ots" | "odg" => "odf",
        _ => return None,
    })
}

pub(super) fn supports(ext: &str) -> bool { family(ext).is_some() }

pub fn is_office_document(ext: &str) -> bool {
    supports(&ext.to_ascii_lowercase())
}

// 只允许结构可核验的无宏文档交给系统处理程序。
pub fn registered_document_format(ext: &str) -> bool {
    matches!(ext, "docx" | "dotx" | "pptx" | "ppsx" | "potx" | "xlsx" | "xltx" | "vsdx" | "xps" | "oxps")
}

fn passive_relationships(xml: &[u8]) -> bool {
    use quick_xml::events::Event;
    if std::str::from_utf8(xml).is_err() || xml.contains(&0) { return false; }
    let mut reader = quick_xml::Reader::from_reader(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Empty(tag) | Event::Start(tag)) => {
                for attr in tag.attributes() {
                    let Ok(attr) = attr else { return false; };
                    let Ok(value) = attr.decode_and_unescape_value(reader.decoder()) else { return false; };
                    let value = value.trim().to_ascii_lowercase();
                    match attr.key.local_name().as_ref() {
                        b"TargetMode" if value != "internal" => return false,
                        b"Target" if value.contains([':', '\\', '%']) || value.starts_with("//") => return false,
                        b"ContentType" | b"Type" if ["macroenabled", "vbaproject", "activex", "oleobject",
                            "externallink", "attachedtemplate", "afchunk"].iter().any(|s| value.contains(s)) => return false,
                        _ => {}
                    }
                }
            }
            Ok(Event::DocType(_)) | Err(_) => return false,
            Ok(Event::Eof) => return true,
            _ => {}
        }
    }
}

// 限制包体大小、解压量和关系表，拒绝活动内容和外部引用。
pub fn registered_document_safe(data: &[u8], ext: &str) -> bool {
    if !registered_document_format(ext) || !data.starts_with(b"PK\x03\x04") || data.len() > 32 << 20 {
        return false;
    }
    let Ok(mut zip) = open_zip(data) else { return false; };
    if zip.len() > 4096 { return false; }
    let mut main = false;
    let mut types = false;
    let mut rels = false;
    let mut total = 0u64;
    let mut checks = 0u64;
    for i in 0..zip.len() {
        let Ok(file) = zip.by_index(i) else { return false; };
        let name = file.name().to_ascii_lowercase();
        total = total.saturating_add(file.size());
        if total > 96 << 20 || file.enclosed_name().is_none() || name.contains([':', '\\', '\0'])
            || ["vbaproject", "activex/", "embeddings/", "externallinks/", "macrosheets/", "customui/",
                "connections.xml", "querytables/", ".bin", ".vba", ".exe", ".js", ".html"]
                .iter().any(|s| name.contains(s))
        {
            return false;
        }
        main |= match ext {
            "docx" | "dotx" => name == "word/document.xml",
            "pptx" | "ppsx" | "potx" => name == "ppt/presentation.xml",
            "xlsx" | "xltx" => name == "xl/workbook.xml",
            "vsdx" => name == "visio/document.xml",
            _ => name.ends_with(".fdseq"),
        };
        types |= name == "[content_types].xml";
        rels |= name == "_rels/.rels";
        if name.ends_with(".rels") || name == "[content_types].xml" {
            checks = checks.saturating_add(file.size());
            if checks > 4 << 20 { return false; }
            let size = file.size();
            let mut xml = Vec::new();
            if file.take(size + 1).read_to_end(&mut xml).is_err() || xml.len() as u64 != size
                || !passive_relationships(&xml)
            {
                return false;
            }
        }
    }
    main && types && rels
}

pub fn registered_preview_png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    if !(1..=2048).contains(&width) || !(1..=2048).contains(&height)
        || rgba.len() != (width * height * 4) as usize { return None; }
    let Preview::Png { bytes, .. } = super::encode_rgba(rgba, width, height).ok()? else { return None; };
    Some(bytes)
}

#[cfg(test)]
fn preview(data: &[u8], ext: &str, edge: u32) -> Result<Preview, Error> {
    preview_page(data,ext,edge,0,&std::sync::atomic::AtomicBool::new(false))
}

pub(super) fn preview_page(data: &[u8], ext: &str, edge: u32, page:u16, cancel:&std::sync::atomic::AtomicBool) -> Result<Preview, Error> {
    let format = family(ext).ok_or(Error::Unsupported)?;
    if format == "legacy" {
        let summary = read_summary(data)?;
        return summary_preview(&summary, edge);
    }
    if data.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        return Err(Error::PreviewUnavailable);
    }
    if format=="docx" {
        let doc=super::word::preview(data,edge,page,cancel);
        if page!=0 || doc.is_ok() || matches!(doc, Err(Error::Cancelled)){return doc;}
    }
    if format=="pptx" {
        let slide=super::slides::preview(data,edge,page,cancel);
        if page!=0 || slide.is_ok() || matches!(slide, Err(Error::Cancelled)){return slide;}
    }
    let table_error = if matches!(format,"xlsx"|"xlsb") {
        match spreadsheet_preview(data,format,page,cancel) {
            Ok(table)=>return Ok(table),
            Err(e) if page!=0 || matches!(e,Error::Cancelled)=>return Err(e),
            Err(e)=>Some(e),
        }
    } else { None };
    let mut zip = open_zip(data)?;
    let covers: &[(&str, &str)] = if format == "odf" {
        &[("Thumbnails/thumbnail.png", "png")]
    } else {
        &[("docProps/thumbnail.jpeg", "jpg"), ("docProps/thumbnail.jpg", "jpg"),
          ("docProps/thumbnail.png", "png")]
    };
    for &(entry, kind) in covers {
        let Ok(file) = zip.by_name(entry) else { continue; };
        if file.size() == 0 || file.size() > COVER_LIMIT as u64 { continue; }
        let mut bytes = Vec::new();
        if file.take(COVER_LIMIT as u64 + 1).read_to_end(&mut bytes).is_ok()
            && bytes.len() <= COVER_LIMIT
            && let Ok(image) = raster_preview(&bytes, kind, edge)
        {
            tracing::debug!(format = ext, source = "office-thumbnail", "decoded office preview");
            return Ok(image);
        }
    }
    drop(zip);
    tracing::debug!(format = ext, source = "office-content", "reading office content");
    match format {
        "xlsx" | "xlsb" => Err(table_error.unwrap_or(Error::PreviewUnavailable)),
        _ => match document_preview(data, format)? {
            Preview::Text { text, .. } if text.trim().is_empty() => Err(Error::PreviewUnavailable),
            preview => Ok(preview),
        },
    }
}

fn read_summary(data: &[u8]) -> Result<Vec<u8>, Error> {
    if !data.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") { return Err(Error::PreviewUnavailable); }
    let _sta = crate::shell::Sta::enter().map_err(|_| Error::PreviewUnavailable)?;
    let unavailable = |_| Error::PreviewUnavailable;
    unsafe {
        let bytes = CreateILockBytesOnHGlobal(None, true).map_err(unavailable)?;
        let mut written = 0;
        bytes.WriteAt(0, data.as_ptr().cast(), data.len() as u32, Some(&mut written)).map_err(unavailable)?;
        if written as usize != data.len() { return Err(Error::InvalidRecord); }
        let mode = STGM_READ | STGM_SHARE_EXCLUSIVE;
        let storage = StgOpenStorageOnILockBytes(&bytes, None::<&IStorage>, mode, None, None).map_err(unavailable)?;
        let stream = storage.OpenStream(w!("\u{5}SummaryInformation"), None, mode, 0).map_err(unavailable)?;
        let mut payload = vec![0u8; COVER_LIMIT + 1];
        let mut n = 0;
        stream.Read(payload.as_mut_ptr().cast(), payload.len() as u32, Some(&mut n)).ok().map_err(unavailable)?;
        if n as usize > COVER_LIMIT { return Err(Error::PreviewTooLarge); }
        payload.truncate(n as usize);
        Ok(payload)
    }
}

fn number(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

// 仅解析 SummaryInformation 的内嵌 Windows DIB，不执行图元或加载对象。
fn summary_bitmap(data: &[u8]) -> Option<&[u8]> {
    if !data.starts_with(&[0xfe, 0xff]) || number(data, 24)? != 1 { return None; }
    let section = data.get(number(data, 44)?..)?;
    let section = section.get(..number(section, 0)?)?;
    let count = number(section, 4)?;
    if count > 1024 { return None; }
    for i in 0..count {
        if number(section, 8 + i * 8)? != 17 { continue; }
        let value = section.get(number(section, 12 + i * 8)?..)?;
        if number(value, 0)? != 0x47 { return None; }
        let clip = value.get(8..)?.get(..number(value, 4)?)?;
        if number(clip, 0)? != u32::MAX as usize || !matches!(number(clip, 4)?, 8 | 17) {
            return None;
        }
        return clip.get(8..);
    }
    None
}

fn summary_preview(data: &[u8], edge: u32) -> Result<Preview, Error> {
    let dib = summary_bitmap(data).ok_or(Error::PreviewUnavailable)?;
    let header = number(dib, 0).ok_or(Error::InvalidRecord)?;
    if !matches!(header, 40 | 108 | 124) || dib.len() <= header
        || !matches!(number(dib, 12), Some(0x0018_0001 | 0x0020_0001))
        || number(dib, 16) != Some(0) || number(dib, 32) != Some(0)
    {
        return Err(Error::PreviewUnavailable);
    }
    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&((dib.len() + 14) as u32).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&((header + 14) as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    tracing::debug!(source = "office-summary-dib", "reading embedded bitmap");
    raster_preview(&bmp, "bmp", edge)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;
    use std::io::{Cursor, Write};
    use windows::Win32::System::Com::{STGM_CREATE, STGM_READWRITE};
    use windows::Win32::System::Com::StructuredStorage::StgCreateDocfileOnILockBytes;

    #[test]
    fn registered_stream_rejects_active_external_and_wrong_format() {
        let build = |rel: &'static [u8], extra| {
            let mut files: Vec<(&str, &[u8])> = vec![("[Content_Types].xml", b"<Types/>"),
                ("word/document.xml", b"<document/>"), ("_rels/.rels", rel)];
            if extra { files.push(("word/vbaProject.bin", b"test")); }
            package(&files)
        };
        let valid = build(br#"<Relationship Target="word/document.xml"/>"#, false);
        assert!(registered_document_safe(&valid, "docx"));
        assert!(!registered_document_safe(&valid, "docm"));
        assert!(!registered_document_safe(&valid, "vsdx"));
        assert!(!registered_document_safe(&build(b"<Relationships/>", true), "docx"));
        assert!(!registered_document_safe(&build(br#"<Relationship TargetMode="Extern&#97;l"/>"#, false), "docx"));
        assert!(!registered_document_safe(&build(br#"<Relationship Target="https://example.invalid"/>"#, false), "docx"));
        assert!(!registered_document_safe(b"PK\x03\x04", "docx"));
        assert!(registered_preview_png(&[0; 4], 1, 1).unwrap().starts_with(b"\x89PNG"));
        assert!(registered_preview_png(&[0; 4], u32::MAX, 1).is_none());
    }

    fn package(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for &(name, data) in entries {
            writer.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn word_numbers_draw_before_the_hanging_indent() {
        let doc=r#"<w:document xmlns:w="w"><w:body>
            <w:p><w:pPr><w:numPr><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>Heading</w:t></w:r></w:p>
            <w:sectPr><w:pgSz w:w="8000" w:h="4000"/><w:pgMar w:left="400" w:right="400" w:top="400" w:bottom="400"/></w:sectPr>
            </w:body></w:document>"#;
        let list=br#"<w:numbering xmlns:w="w"><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0">
            <w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="1000" w:hanging="600"/></w:pPr></w:lvl>
            </w:abstractNum><w:num w:numId="3"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#;
        let data=package(&[("word/document.xml",doc.as_bytes()),("word/numbering.xml",list)]);
        let Preview::Png{bytes,..}=preview_page(&data,"docx",800,0,&std::sync::atomic::AtomicBool::new(false)).unwrap() else{panic!()};
        let image=image::load_from_memory(&bytes).unwrap().into_rgb8();
        let ink=|x1,x2| (x1..x2).any(|x|(40..72).any(|y|image.get_pixel(x,y).0[0]<200));
        assert!(ink(80,115) && !ink(115,136) && ink(140,230));
    }

    #[test]
    fn word_margins_follow_page_variants_and_ignore_stale_results() {
        let doc=br#"<w:document xmlns:w="w" xmlns:r="r"><w:body>
          <w:p><w:r><w:t>Body</w:t><w:br w:type="page"/><w:t>Body</w:t><w:br w:type="page"/><w:t>Body</w:t></w:r></w:p>
          <w:sectPr><w:titlePg/><w:pgSz w:w="8000" w:h="4000"/>
          <w:pgMar w:left="400" w:right="400" w:top="800" w:bottom="800" w:header="200" w:footer="200"/>
          <w:headerReference w:type="first" r:id="a"/><w:headerReference w:type="even" r:id="b"/><w:headerReference w:type="default" r:id="c"/>
          <w:footerReference w:type="first" r:id="f"/><w:footerReference w:type="even" r:id="f"/><w:footerReference w:type="default" r:id="f"/>
          </w:sectPr></w:body></w:document>"#;
        let rel=br#"<Relationships><Relationship Id="a" Type="r/header" Target="first.xml"/>
          <Relationship Id="b" Type="r/header" Target="second.xml"/><Relationship Id="c" Type="r/header" Target="regular.xml"/>
          <Relationship Id="f" Type="r/footer" Target="bottom.xml"/><Relationship Id="s" Type="r/settings" Target="options.xml"/></Relationships>"#;
        let header=|color:&str|format!(r#"<w:hdr xmlns:w="w"><w:p><w:r><w:rPr><w:color w:val="{color}"/><w:b/></w:rPr><w:t>HEADER</w:t></w:r></w:p></w:hdr>"#);
        let (a,b,c)=(header("FF0000"),header("00FF00"),header("0000FF"));
        let make=|fields:&str|{
            let footer=format!(r#"<w:ftr xmlns:w="w"><w:sdt><w:sdtContent><w:p><w:pPr><w:jc w:val="right"/></w:pPr>{fields}</w:p></w:sdtContent></w:sdt></w:ftr>"#);
            package(&[("word/document.xml",doc),("word/_rels/document.xml.rels",rel),
                ("word/first.xml",a.as_bytes()),("word/second.xml",b.as_bytes()),("word/regular.xml",c.as_bytes()),
                ("word/options.xml",br#"<w:settings xmlns:w="w"><w:evenAndOddHeaders/></w:settings>"#),
                ("word/bottom.xml",footer.as_bytes())])
        };
        let actual=make(r#"<w:r><w:fldChar w:fldCharType="begin"/><w:instrText> PA</w:instrText><w:instrText>GE </w:instrText>
            <w:fldChar w:fldCharType="separate"/><w:t>999</w:t><w:fldChar w:fldCharType="end"/><w:t>/</w:t></w:r>
            <w:fldSimple w:instr="NUMPAGES"><w:r><w:t>888</w:t></w:r></w:fldSimple>"#);
        for page in 0..3 {
            let render=|data:&[u8]|{
                let Preview::Png{bytes,pdf_page_count,..}=preview_page(data,"docx",800,page,&std::sync::atomic::AtomicBool::new(false)).unwrap() else{panic!()};
                assert_eq!(pdf_page_count,Some(3));
                image::load_from_memory(&bytes).unwrap().to_rgb8()
            };
            let im=render(&actual);
            let expected=make(&format!("<w:r><w:t>{}</w:t><w:t>/</w:t><w:t>3</w:t></w:r>",page+1));
            assert!(im==render(&expected));
            assert!((20..65).any(|y|(40..160).any(|x|{
                let rgb=im.get_pixel(x,y).0;
                rgb[page as usize]>230 && rgb[(page as usize+1)%3]<90 && rgb[(page as usize+2)%3]<90
            })));
            assert!((345..385).any(|y|(710..760).any(|x|im.get_pixel(x,y).0[0]<120)));
            assert!((80..115).any(|y|(40..125).any(|x|im.get_pixel(x,y).0[0]<120)));
        }
    }

    #[test]
    fn word_pages_layout_and_cancellation() {
        use std::sync::atomic::AtomicBool;
        let cancel=AtomicBool::new(false);
        let mut png=Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[8u8,144,201,255].repeat(32),8,4,image::ExtendedColorType::Rgba8).unwrap();
        let doc=r#"<w:document xmlns:w="w" xmlns:r="r"><w:body>
          <w:tbl><w:tr><w:tc><w:tcPr><w:shd w:fill="CE2020"/></w:tcPr><w:p><w:r><w:t>示例</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
          <w:p><w:r><w:br w:type="page"/><w:drawing><extent cx="1270000" cy="635000"/><blip r:embed="one"/></w:drawing></w:r></w:p>
          <w:p><w:r><w:t>Text &amp; &lt;safe&gt;</w:t></w:r></w:p>
          <w:sectPr><w:pgSz w:w="8000" w:h="4000"/><w:pgMar w:left="400" w:right="400" w:top="400" w:bottom="400"/></w:sectPr>
          </w:body></w:document>"#;
        let data=package(&[("word/document.xml",doc.as_bytes()),("word/media/image.png",&png),
          ("word/_rels/document.xml.rels",br#"<Relationships><Relationship Id="one" Type="r/image" Target="media/image.png"/></Relationships>"#)]);
        for (page,x,rgb) in [(0,300,[206,32,32]),(1,50,[8,144,201])] {
            let Preview::Png{bytes,width,height,pdf_page_count,..}=preview_page(&data,"docx",400,page,&cancel).unwrap() else{panic!()};
            assert_eq!((width,height,pdf_page_count),(400,200,Some(2)));
            let im=image::load_from_memory(&bytes).unwrap().to_rgb8();
            assert_eq!(im.get_pixel(x,30).0,rgb);
            assert_eq!(im.get_pixel(5,5).0,[255;3]);
        }
        assert!(preview_page(&data,"docx",400,2,&cancel).is_err());
        let long=doc.replace("Text &amp; &lt;safe&gt;",&"自动换行".repeat(400));
        let flow=package(&[("word/document.xml",long.as_bytes())]);
        assert!(matches!(preview_page(&flow,"docm",400,2,&cancel),Ok(Preview::Png{pdf_page_count:Some(3..),..})));
        cancel.store(true,std::sync::atomic::Ordering::Relaxed);
        assert!(matches!(preview_page(&data,"dotx",400,0,&cancel),Err(Error::Cancelled)));
    }

    #[test]
    fn slide_order_images_layout_and_cancellation() {
        use std::sync::atomic::AtomicBool;
        let cancel=AtomicBool::new(false);
        let mut png=Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[8u8, 144, 201, 255].repeat(32),8,4,image::ExtendedColorType::Rgba8).unwrap();
        let data=package(&[
            ("ppt/presentation.xml",br#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst><p:sldId id="257" r:id="two"/><p:sldId id="256" r:id="one"/><p:sldId id="258" r:id="bad"/></p:sldIdLst><p:sldSz cx="5080000" cy="2540000"/></p:presentation>"#),
            ("ppt/_rels/presentation.xml.rels",br#"<Relationships><Relationship Id="one" Type="x/slide" Target="slides/slide1.xml"/><Relationship Id="two" Type="x/slide" Target="slides/slide2.xml"/><Relationship Id="bad" Type="x/slide" TargetMode="External" Target="https://invalid.example/slide.xml"/></Relationships>"#),
            ("ppt/slides/slide2.xml",br#"<p:sld xmlns:p="p" xmlns:a="a"><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="445566"/></a:solidFill></p:bgPr></p:bg><p:spTree><p:grpSp><p:grpSpPr><a:xfrm><a:off x="1270000" y="0"/><a:ext cx="2540000" cy="2540000"/><a:chOff x="0" y="0"/><a:chExt cx="2540000" cy="2540000"/></a:xfrm></p:grpSpPr><p:sp><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2540000" cy="2540000"/></a:xfrm><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></p:spPr><p:txBody><a:p><a:r><a:t>Title &amp; &lt;safe&gt;</a:t></a:r></a:p></p:txBody></p:sp></p:grpSp></p:spTree></p:cSld></p:sld>"#),
            ("ppt/theme/theme1.xml",br#"<theme><clrScheme><accent1><srgbClr val="CB3920"/></accent1></clrScheme></theme>"#),
            ("ppt/slides/slide1.xml",br#"<sld xmlns:r="r"><cSld><spTree><pic><blipFill><blip r:embed="photo"/></blipFill><spPr><xfrm><off x="0" y="0"/><ext cx="2540000" cy="1270000"/></xfrm></spPr></pic></spTree></cSld></sld>"#),
            ("ppt/slides/_rels/slide1.xml.rels",br#"<Relationships><Relationship Id="photo" Type="x/image" Target="../media/image1.png"/></Relationships>"#),
            ("ppt/media/image1.png",&png),("docProps/thumbnail.png",&png),
        ]);
        let read=|page|{
            let Preview::Png{width,height,bytes,pdf_page_count,..}=preview_page(&data,"pptx",400,page,&cancel).unwrap() else{panic!()};
            assert_eq!((width,height,pdf_page_count),(400,200,Some(3)));
            image::load_from_memory(&bytes).unwrap().into_rgba8()
        };
        let first=read(0);
        assert_eq!(first.get_pixel(12,120).0,[68,85,102,255]);
        assert_eq!(first.get_pixel(180,120).0,[203,57,32,255]);
        let second=read(1);
        assert_eq!(second.get_pixel(80,40).0,[8,144,201,255]);
        assert_eq!(second.get_pixel(360,150).0,[255;4]);
        assert!(preview_page(&data,"pptx",400,2,&cancel).is_err());
        assert!(preview_page(&data,"pptx",400,3,&cancel).is_err());
        cancel.store(true,std::sync::atomic::Ordering::Relaxed);
        assert!(matches!(preview_page(&data,"pptx",400,0,&cancel),Err(Error::Cancelled)));
    }
    #[test]
    fn worksheet_navigation_skips_hidden_and_non_grid_tabs() {
        use calamine::{Sheet, SheetType::*, SheetVisible::*};
        let sheets=[
            Sheet{name:"隐藏".into(),typ:WorkSheet,visible:Hidden},
            Sheet{name:"一季度".into(),typ:WorkSheet,visible:Visible},
            Sheet{name:"汇总图".into(),typ:ChartSheet,visible:Visible},
            Sheet{name:"不可见".into(),typ:WorkSheet,visible:VeryHidden},
            Sheet{name:"二季度".into(),typ:WorkSheet,visible:Visible},
        ];
        assert_eq!(super::super::visible_sheet(&sheets,0).unwrap(),("一季度".into(),2));
        assert_eq!(super::super::visible_sheet(&sheets,1).unwrap(),("二季度".into(),2));
        assert!(super::super::visible_sheet(&sheets,2).is_err());
    }

    #[test]
    fn preview_office_only_uses_embedded_cover_or_static_document() {
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[70u8, 50, 23, 255].repeat(32), 8, 4, image::ExtendedColorType::Rgba8).unwrap();
        for (ext, entry) in [("docm", "docProps/thumbnail.png"), ("pptx", "docProps/thumbnail.png"),
            ("xltx", "docProps/thumbnail.png"), ("odt", "Thumbnails/thumbnail.png")]
        {
            let data = package(&[(entry, &png), ("word/vbaProject.bin", b"never read")]);
            assert!(matches!(preview(&data, ext, 8), Ok(Preview::Png { width: 8, height: 4, .. })));
        }
        let data = package(&[
            ("docProps/thumbnail.jpeg", b"invalid"),
            ("word/vbaProject.bin", b"ignored"),
            ("word/document.xml", b"<p><t>Static text</t></p>"),
        ]);
        let Preview::Text {text, ..} = preview(&data, "dotm", 100).unwrap() else { panic!() };
        assert_eq!(text.trim(), "Static text");
        let slides = package(&[("ppt/slides/slide2.xml", b"<p><t>Two</t></p>"),
            ("ppt/slides/slide1.xml", b"<p><t>One</t></p>")]);
        let Preview::Text {text, ..} = preview(&slides, "ppsx", 100).unwrap() else { panic!() };
        assert_eq!(text.trim(), "One\nTwo");
    }

    #[test]
    fn preview_office_legacy_compound_file_reads_only_summary_dib() {
        let mut summary = vec![0u8; 124];
        summary[..2].copy_from_slice(&[0xfe, 0xff]);
        for (at, number) in [(24, 1u32), (44, 48), (48, 76), (52, 1), (56, 17), (60, 16),
            (64, 0x47), (68, 52), (72, u32::MAX), (76, 8), (80, 40), (84, 1), (88, 1),
            (92, 0x0018_0001), (100, 4), (120, 0x00ff_8040)]
        {
            summary[at..at + 4].copy_from_slice(&number.to_le_bytes());
        }
        assert!(summary_bitmap(&summary[..100]).is_none());
        let _sta = crate::shell::Sta::enter().unwrap();
        let data = unsafe {
            let bytes = CreateILockBytesOnHGlobal(None, true).unwrap();
            {
                let storage = StgCreateDocfileOnILockBytes(&bytes, STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE, 0).unwrap();
                let stream = storage.CreateStream(w!("\u{5}SummaryInformation"),
                    STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE, 0, 0).unwrap();
                let mut written = 0;
                stream.Write(summary.as_ptr().cast(), summary.len() as u32, Some(&mut written)).ok().unwrap();
                assert_eq!(written as usize, summary.len());
            }
            let mut data = vec![0u8; 65_536];
            let mut count = 0;
            bytes.ReadAt(0, data.as_mut_ptr().cast(), data.len() as u32, Some(&mut count)).unwrap();
            data.truncate(count as usize);
            data
        };
        assert_eq!(read_summary(&data).unwrap(), summary);
        assert!(matches!(preview(&data, "ppt", 64), Ok(Preview::Png { width: 1, height: 1, .. })));
        summary[76..80].copy_from_slice(&3u32.to_le_bytes());
        assert!(summary_bitmap(&summary).is_none());
    }
}
