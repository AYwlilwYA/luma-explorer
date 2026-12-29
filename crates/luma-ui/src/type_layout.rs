//! 详情列按类型及云状态复用排版，列宽变化不重建文本。
use crate::{LumaCanvas, RectF, Rgba};
use std::collections::VecDeque;
use windows::Win32::Graphics::{
    Direct2D::{D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE},
    DirectWrite::*,
};

const LIMIT: usize = 96;

struct Label {
    kind: String,
    status: String,
    full: IDWriteTextLayout,
    short: IDWriteTextLayout,
    width: f32,
}

#[derive(Default)]
pub(crate) struct TypeLayouts {
    labels: VecDeque<Label>,
    #[cfg(test)]
    builds: usize,
}

impl TypeLayouts {
    fn get(
        &mut self,
        factory: &IDWriteFactory,
        font: &IDWriteTextFormat,
        kind: &str,
        status: &str,
    ) -> windows::core::Result<&Label> {
        if let Some(i) = self
            .labels
            .iter()
            .position(|v| v.kind == kind && v.status == status)
        {
            return Ok(&self.labels[i]);
        }
        let layout = |text: &str| -> windows::core::Result<IDWriteTextLayout> {
            let wide: Vec<_> = text.encode_utf16().collect();
            unsafe {
                let value = factory.CreateTextLayout(&wide, font, 16384., 48.)?;
                value.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                value.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                value.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(value)
            }
        };
        let full = layout(&format!("{kind} · {status}"))?;
        let short = layout(kind)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            full.GetMetrics(&mut metrics)?;
            let trim = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            let sign = factory.CreateEllipsisTrimmingSign(font)?;
            short.SetTrimming(&trim, Some(&sign))?;
        }
        #[cfg(test)]
        {
            self.builds += 2;
        }
        if self.labels.len() == LIMIT {
            self.labels.pop_back();
        }
        self.labels.push_front(Label {
            kind: kind.into(),
            status: status.into(),
            full,
            short,
            width: metrics.widthIncludingTrailingWhitespace.ceil() + 2.,
        });
        Ok(&self.labels[0])
    }
}

impl Label {
    fn fit(&self, w: f32, h: f32) -> windows::core::Result<&IDWriteTextLayout> {
        let value = if w >= self.width {
            &self.full
        } else {
            &self.short
        };
        unsafe {
            if value.GetMaxWidth() != w {
                value.SetMaxWidth(w)?;
            }
            if value.GetMaxHeight() != h {
                value.SetMaxHeight(h)?;
            }
        }
        Ok(value)
    }
}

impl LumaCanvas {
    pub fn document_type_width(&self, kind: &str, status: &str) -> f32 {
        self.type_layouts
            .borrow_mut()
            .get(&self.dwrite, &self.fmt_caption, kind, status)
            .map(|label| label.width + 31.)
            .unwrap_or_else(|_| {
                self.measure_text_width(&format!("{kind} · {status}"), crate::TextStyle::Caption)
                    + 36.
            })
    }

    pub(crate) fn draw_type_label(
        &self,
        rect: RectF,
        kind: &str,
        status: &str,
        color: Rgba,
    ) -> bool {
        let mut cache = self.type_layouts.borrow_mut();
        let Ok(layout) = cache
            .get(&self.dwrite, &self.fmt_caption, kind, status)
            .and_then(|label| label.fit(rect.w, rect.h))
        else {
            return false;
        };
        let mut origin = D2D1_ELLIPSE::default().point;
        origin.X = rect.x;
        origin.Y = rect.y;
        unsafe {
            self.brush.SetColor(&color.to_d2d());
            self.target
                .DrawTextLayout(origin, layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        true
    }
}

#[test]
fn document_types_reuse_layouts_when_resized() -> windows::core::Result<()> {
    use windows::core::w;
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let font = unsafe {
        factory.CreateTextFormat(
            w!("Microsoft YaHei UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            11.5,
            w!("zh-CN"),
        )?
    };
    let mut cache = TypeLayouts::default();
    let start = std::time::Instant::now();
    for i in 0..10000 {
        let status = ["文件夹未固定", "已设置文件夹保留", "云文件夹"][i % 3];
        let label = cache.get(&factory, &font, "文件夹", status)?;
        let width = (i % 250 + 16) as f32;
        let layout = label.fit(width, 28.)?;
        assert_eq!(layout == &label.full, width >= label.width);
        assert_eq!(unsafe { layout.GetMaxWidth() }, width);
    }
    println!(
        "rows=10000 builds={} elapsed_us={}",
        cache.builds,
        start.elapsed().as_micros()
    );
    assert_eq!(cache.builds, 6);
    for i in 0..LIMIT + 1 {
        cache.get(&factory, &font, &i.to_string(), "本机可用")?;
    }
    assert_eq!(cache.labels.len(), LIMIT);
    assert!(!cache.labels.iter().any(|v| v.kind == "文件夹"));
    Ok(())
}
