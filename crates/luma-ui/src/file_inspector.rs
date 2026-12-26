//! 文件检查器只展示已加载的属性，不触发磁盘读取。
use crate::icons::LumaIcon;

pub struct Inspector<'a> {
    pub icon: LumaIcon,
    pub name: &'a str,
    pub kind: &'a str,
    pub stats: [(&'a str, &'a str); 2],
    pub fields: &'a [(&'a str, &'a str)],
}

fn row_height(height: f32, rows: usize) -> f32 {
    ((height - 172.) / rows.max(1) as f32).clamp(38., 62.)
}

#[cfg(windows)]
impl crate::LumaCanvas {
    pub fn draw_file_inspector(
        &self,
        bounds: crate::RectF,
        spec: &Inspector<'_>,
        pal: &crate::theme::LumaPalette,
        alpha: f32,
    ) {
        use crate::{RectF, widgets::TextStyle as T};
        if bounds.w < 2. || bounds.h < 2. {
            return;
        }
        let x = bounds.x + 14.;
        let top = bounds.y;
        let w = (bounds.w - 28.).max(0.);
        let muted = pal.text_secondary.mul_alpha(alpha);
        let ink = pal.text_primary.mul_alpha(alpha);
        let accent = pal.accent.mul_alpha(alpha);
        self.push_clip(bounds);
        self.fill_rect(bounds, pal.sidebar_bg.mul_alpha(alpha));
        self.draw_line(
            bounds.x,
            top,
            bounds.x,
            bounds.bottom(),
            1.,
            pal.card_border.mul_alpha(alpha),
        );
        self.draw_text_vcenter(
            "详细信息",
            RectF::new(x, top + 7., w, 24.),
            T::BodyBold,
            ink,
        );
        self.fill_rounded(
            RectF::new(x, top + 43., 40., 40.),
            11.,
            pal.accent.mul_alpha(0.12 * alpha),
        );
        self.draw_luma_icon(spec.icon, x + 20., top + 63., 23., accent);
        self.draw_text_vcenter(
            spec.name,
            RectF::new(x + 50., top + 40., (w - 50.).max(0.), 22.),
            T::BodyBold,
            ink,
        );
        self.draw_text_vcenter(
            spec.kind,
            RectF::new(x + 50., top + 63., (w - 50.).max(0.), 19.),
            T::Caption,
            muted,
        );
        let col = (w - 8.).max(0.) * 0.5;
        for (i, (label, value)) in spec.stats.iter().enumerate() {
            let left = x + (col + 8.) * i as f32;
            self.fill_rounded(
                RectF::new(left, top + 100., col, 56.),
                9.,
                pal.card_bg.mul_alpha(alpha),
            );
            self.draw_text_vcenter(
                label,
                RectF::new(left + 9., top + 105., (col - 18.).max(0.), 18.),
                T::Caption,
                muted,
            );
            self.draw_text_vcenter(
                value,
                RectF::new(left + 9., top + 124., (col - 18.).max(0.), 25.),
                T::BodyBold,
                if i == 0 { accent } else { ink },
            );
        }
        let row = row_height(bounds.h, spec.fields.len());
        for (i, (label, value)) in spec.fields.iter().enumerate() {
            let y = top + 168. + row * i as f32;
            if y >= bounds.bottom() {
                break;
            }
            self.draw_text_vcenter(label, RectF::new(x, y, w, 17.), T::Caption, muted);
            self.draw_text_vcenter(value, RectF::new(x, y + 17., w, 21.), T::Body, ink);
        }
        self.pop_clip();
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn compact_layout_is_bounded() {
        assert_eq!(super::row_height(100., 5), 38.);
        assert!(super::row_height(450., 5) * 5. <= 278.);
        assert_eq!(super::row_height(900., 0), 62.);
    }
}
