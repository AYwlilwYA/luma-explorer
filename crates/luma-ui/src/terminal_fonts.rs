use std::sync::OnceLock;
use windows::{
    Win32::Graphics::DirectWrite::*,
    core::{HSTRING, Interface, Result, w},
};

pub const DEFAULT: &str = "JetBrains Mono";

fn bundled() -> Option<&'static IDWriteFontCollection> {
    static PRIVATE: OnceLock<Option<IDWriteFontCollection>> = OnceLock::new();
    PRIVATE.get_or_init(|| load_private().ok()).as_ref()
}

// 只在进程共享的 DirectWrite 工厂中注册内存字体。
fn load_private() -> Result<IDWriteFontCollection> {
    let files: [&[u8]; 4] = [
        include_bytes!("../../../vendor/jetbrains-mono/JetBrainsMono-Regular.ttf"),
        include_bytes!("../../../vendor/jetbrains-mono/JetBrainsMono-Bold.ttf"),
        include_bytes!("../../../vendor/jetbrains-mono/JetBrainsMono-Italic.ttf"),
        include_bytes!("../../../vendor/jetbrains-mono/JetBrainsMono-BoldItalic.ttf"),
    ];
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let modern: IDWriteFactory5 = factory.cast()?;
        let builder = modern.CreateFontSetBuilder()?;
        let loader = modern.CreateInMemoryFontFileLoader()?;
        factory.RegisterFontFileLoader(&loader)?;
        let result = (|| {
            for file in files {
                let reference = loader.CreateInMemoryFontFileReference(
                    &factory,
                    file.as_ptr().cast(),
                    file.len() as u32,
                    None,
                )?;
                builder.AddFontFile(&reference)?;
            }
            modern
                .CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?
                .cast()
        })();
        if result.is_err() {
            let _ = factory.UnregisterFontFileLoader(&loader);
        }
        result
    }
}

fn system() -> Option<IDWriteFontCollection> {
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let mut collection = None;
        factory
            .GetSystemFontCollection(&mut collection, false)
            .ok()?;
        collection
    }
}

fn mono_name(family: IDWriteFontFamily) -> Option<String> {
    unsafe {
        let font: IDWriteFont1 = family
            .GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )
            .ok()?
            .cast()
            .ok()?;
        if !font.IsMonospacedFont().as_bool() || font.IsSymbolFont().as_bool() {
            return None;
        }
        let names = family.GetFamilyNames().ok()?;
        let mut index = 0;
        let mut found = Default::default();
        names
            .FindLocaleName(w!("en-us"), &mut index, &mut found)
            .ok()?;
        if !found.as_bool() {
            index = 0;
        }
        let len = names.GetStringLength(index).ok()? as usize;
        if !(1..=128).contains(&len) {
            return None;
        }
        let mut buf = vec![0; len + 1];
        names.GetString(index, &mut buf).ok()?;
        String::from_utf16(&buf[..len])
            .ok()
            .filter(|s| !s.starts_with('@'))
    }
}

pub fn families() -> Vec<String> {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            let mut names = Vec::new();
            if let Some(collection) = system() {
                unsafe {
                    for i in 0..collection.GetFontFamilyCount() {
                        if let Some(name) = collection.GetFontFamily(i).ok().and_then(mono_name) {
                            names.push(name);
                        }
                    }
                }
            }
            if bundled().is_some() {
                names.push(DEFAULT.to_string());
            }
            names.sort_by_cached_key(|s| (s != DEFAULT, s.to_lowercase()));
            names.dedup();
            names
        })
        .clone()
}

pub fn resolve(requested: &str) -> String {
    if (requested.is_empty() || requested == DEFAULT) && bundled().is_some() {
        return DEFAULT.into();
    }
    let names = families();
    for preferred in [
        requested,
        DEFAULT,
        "Cascadia Mono",
        "Consolas",
        "Courier New",
    ] {
        if let Some(name) = names
            .iter()
            .find(|name| name.eq_ignore_ascii_case(preferred))
        {
            return name.clone();
        }
    }
    names
        .into_iter()
        .next()
        .unwrap_or_else(|| "Consolas".into())
}

pub fn format(
    factory: &IDWriteFactory,
    requested: &str,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
    style: DWRITE_FONT_STYLE,
) -> Result<IDWriteTextFormat> {
    let name = resolve(requested);
    let collection = if name == DEFAULT { bundled() } else { None };
    unsafe {
        factory.CreateTextFormat(
            &HSTRING::from(name),
            collection,
            weight,
            style,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("zh-CN"),
        )
    }
}

// 从实际排版宽度计算一个终端单元格的步长。
pub fn advance(factory: &IDWriteFactory, fmt: &IDWriteTextFormat) -> Result<f32> {
    unsafe {
        let layout = factory.CreateTextLayout(&[b'0' as u16; 16], fmt, 2048., 256.)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        Ok(metrics.width / 16.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_font_and_system_fallback_use_real_metrics() -> Result<()> {
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let names = families();
        assert!(names.iter().any(|s| s == "Consolas"));
        assert_eq!(resolve(""), DEFAULT);
        assert_eq!(resolve("Luma missing family"), DEFAULT);
        assert_eq!(resolve("consolas"), "Consolas");
        let mut widths = vec![];
        for name in ["", "Consolas"] {
            let fmt = format(
                &factory,
                name,
                16.,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )?;
            let width = advance(&factory, &fmt)?;
            widths.push(width);
            assert!((6.0..12.0).contains(&width));
        }
        assert!((widths[0] - 9.6).abs() < 0.1 && (widths[1] - widths[0]).abs() > 0.3);
        let collection = bundled().unwrap();
        let family = unsafe { collection.GetFontFamily(0)? };
        assert_eq!(mono_name(family.clone()).as_deref(), Some(DEFAULT));
        for weight in [DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_BOLD] {
            for style in [DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STYLE_ITALIC] {
                unsafe {
                    let face =
                        family.GetFirstMatchingFont(weight, DWRITE_FONT_STRETCH_NORMAL, style)?;
                    assert_eq!(face.GetSimulations(), DWRITE_FONT_SIMULATIONS_NONE);
                    assert_eq!(face.GetWeight(), weight);
                    assert_eq!(face.GetStyle(), style);
                }
            }
        }
        eprintln!(
            "terminal fonts={} private_faces=4 widths={widths:?}",
            names.len()
        );
        Ok(())
    }
}
