#[cfg(not(windows))]
fn main() {
    eprintln!("This probe requires Windows");
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use key_shell_file_engine::operations::Target;
    use key_shell_file_engine::preview::{Preview, PreviewOptions};
    use key_shell_file_engine::{Browser, Error, ListOptions, Locator, Request};
    use std::path::PathBuf;
    use std::time::Duration;

    fn ready<T>(request: Request<T>) -> Result<T, Box<dyn std::error::Error>> {
        request
            .wait(Duration::from_secs(15))?
            .ok_or_else(|| "request timed out".into())
    }

    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("missing fixture directory")?,
    );
    let browser = Browser::start()?;
    let folder = ready(browser.resolve_location(Locator::Path(root.clone()))?)?;
    let listing =
        ready(browser.list_entries(1, folder.clone(), ListOptions::default(), None, 20)?)?;
    let target = |name: &str| -> Result<Target, Box<dyn std::error::Error>> {
        let entry = listing
            .entries
            .iter()
            .find(|entry| entry.name == name)
            .ok_or_else(|| format!("missing fixture {name}"))?;
        Ok(Target::from_entry(folder.clone(), entry)?)
    };
    let options = PreviewOptions {
        max_edge: 128,
        pdf_page: 0,
    };
    for name in ["sample.png", "sample.svg", "sample.pdf"] {
        let Preview::Png {
            width,
            height,
            bytes,
            pdf_page_count,
            ..
        } = ready(browser.preview(target(name)?, options)?)?
        else {
            return Err(format!("{name} did not produce PNG").into());
        };
        let decoded = image::load_from_memory(&bytes)?;
        assert_eq!((decoded.width(), decoded.height()), (width, height));
        assert!(width.max(height) <= options.max_edge);
        assert!(
            decoded
                .into_rgba8()
                .pixels()
                .any(|pixel| pixel[0] > 160 && pixel[1] < 90 && pixel[3] > 0)
        );
        assert_eq!(
            pdf_page_count,
            if name.ends_with(".pdf") {
                Some(2)
            } else {
                None
            }
        );
        println!("{name}={width}x{height}");
    }
    let second = ready(browser.preview(
        target("sample.pdf")?,
        PreviewOptions {
            pdf_page: 1,
            ..options
        },
    )?)?;
    assert!(matches!(
        second,
        Preview::Png {
            pdf_page_count: Some(2),
            ..
        }
    ));
    let invalid = browser.preview(
        target("sample.pdf")?,
        PreviewOptions {
            pdf_page: 2,
            ..options
        },
    )?;
    assert!(matches!(
        invalid.wait(Duration::from_secs(15)),
        Err(Error::InvalidInput)
    ));
    for name in ["sample.txt", "sample.docx", "sample.pptx"] {
        let result = ready(browser.preview(target(name)?, options)?)?;
        assert!(
            matches!(result, Preview::Text { text, truncated: false } if text.contains("key-shell & preview"))
        );
        println!("{name}=OK");
    }
    let result = ready(browser.preview(target("sample.xlsx")?, options)?)?;
    assert!(
        matches!(result, Preview::Table { rows, truncated: false, .. } if rows.value(0,0) == "key-shell" && rows.value(0,1) == "42")
    );
    let result = ready(browser.preview(target("sample.zip")?, options)?)?;
    assert!(
        matches!(result, Preview::Archive { entries, total_entries: 1 } if entries[0].name == "hello.txt")
    );
    let result = ready(browser.preview(target("sample.wav")?, options)?)?;
    assert!(matches!(result, Preview::Media { mime_type: "audio/wav", size } if size > 12));
    let bytes = ready(browser.preview_media_range(target("sample.wav")?, 8, 4)?)?;
    assert_eq!(bytes, b"WAVE");
    println!("SPREADSHEET_ARCHIVE_MEDIA_RANGE=OK");
    Ok(())
}
