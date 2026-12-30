use crate::RectF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagAction<T> {
    Toggle, Create, ClearFilter, ClearSelection,
    Filter(T), Assign(T), Rename(T), Delete(T),
}

pub struct Item<'a, T> {
    pub id: T,
    pub label: &'a str,
    pub rgb: (f32, f32, f32),
    pub custom: bool,
}

const ROW: f32 = 30.;

pub fn height(count: usize, expanded: bool) -> f32 {
    if expanded { (2 + count) as f32 * ROW } else { ROW }
}

fn clipped(r: RectF, clip: RectF) -> Option<RectF> {
    let top = r.y.max(clip.y);
    let h = r.bottom().min(clip.bottom()) - top;
    (h > 0.).then_some(RectF::new(r.x, top, r.w, h))
}

fn row(clip: RectF, y: f32, custom: bool) -> [RectF; 4] {
    let end = clip.right();
    let x = if custom { end - 88. } else { end - 40. };
    [
        RectF::new(clip.x, y, x - clip.x - 2., 27.),
        RectF::new(x, y, 40., 27.),
        RectF::new(x + 42., y, 22., 27.),
        RectF::new(x + 66., y, 22., 27.),
    ]
}

#[cfg(windows)]
pub fn draw<T: Copy + Eq>(
    c: &crate::LumaCanvas, p: &crate::LumaPalette, clip: RectF, top: f32, items: &[Item<'_, T>],
    expanded: bool, filter: Option<T>, has_selection: bool, feedback: impl Fn(RectF) -> (f32, f32),
) -> Vec<(RectF, TagAction<T>)> {
    use crate::{ButtonTone, LumaIcon, Rgba, TextStyle};
    use TagAction::*;
    let mut hits = Vec::new();
    if clip.w < 150. || clip.h <= 0. { return hits; }
    c.push_clip(clip);
    let mut button = |r: RectF, action: TagAction<T>, label: &str, tinted: bool, enabled: bool| {
        let Some(hit) = clipped(r, clip) else { return };
        let (h, down) = if enabled {
            hits.push((hit, action));
            feedback(hit)
        } else { (0., 0.) };
        if enabled { c.draw_file_shadow(r, 6., p, h, 1.); }
        c.draw_button_rounded(r, 6., label, if tinted { ButtonTone::Tinted } else { ButtonTone::Ghost },
            p,h,0.,if enabled {1.}else{0.42});
        c.fill_rounded(r,6.,p.text_primary.with_alpha(0.09*down));
        let icon = match action {
            Rename(_) => Some((LumaIcon::Rename, p.text_secondary)),
            Delete(_) => Some((LumaIcon::Delete, p.danger)),
            _ => None,
        };
        if let Some((icon, color)) = icon {
            c.draw_luma_icon(icon, r.x + r.w / 2., r.y + r.h / 2., 14., color);
        }
    };
    let end = clip.right();
    let reserved = if filter.is_some() { 102. } else { 60. };
    button(RectF::new(clip.x, top, clip.w - reserved, 27.), Toggle,
        if expanded { "▾ 标记" } else { "▸ 标记" }, false, true);
    if filter.is_some() {
        button(RectF::new(end - 100., top, 40., 27.), ClearFilter, "清除", false, true);
    }
    button(RectF::new(end - 58., top, 58., 27.), Create, "+ 新建", true, true);
    if expanded {
        let y = top + ROW;
        button(RectF::new(clip.x, y, 82., 27.), ClearSelection, "移除标记", false, has_selection);
        c.draw_text_vcenter("仅限 Luma", RectF::new(clip.x + 86., y, clip.w - 86., 27.), TextStyle::Caption, p.text_muted);
        for (i, item) in items.iter().enumerate() {
            let y = top + (2 + i) as f32 * ROW;
            if y >= clip.bottom() { break; }
            if y + ROW <= clip.y { continue; }
            let [name, assign, rename, delete] = row(clip, y, item.custom);
            let active = filter == Some(item.id);
            button(name, Filter(item.id), "", active, true);
            let (r, g, b) = item.rgb;
            c.fill_rounded(RectF::new(name.x + 5., y + 9., 9., 9.), 4.5, Rgba::new(r, g, b, 1.));
            let text = RectF::new(name.x + 19., y, name.w - 20., name.h);
            c.push_clip(text);
            c.draw_text_vcenter(item.label, text, TextStyle::Caption, if active { p.accent } else { p.text_primary });
            c.pop_clip();
            button(assign, Assign(item.id), "应用", false, has_selection);
            if item.custom {
                button(rename, Rename(item.id), "", false, true);
                button(delete, Delete(item.id), "", false, true);
            }
        }
    }
    c.pop_clip();
    hits
}

#[test]
fn tags_scroll_height_and_hit_bounds_match_visible_rows() {
    let clip = RectF::new(8., 100., 174., 74.);
    let cells = row(clip, 88., true);
    assert!(cells.windows(2).all(|pair| pair[0].right() < pair[1].x));
    assert_eq!(cells[3].right(), clip.right());
    assert_eq!(clipped(cells[0], clip).unwrap().h, 15.);
    assert!(clipped(row(clip, 174., false)[0], clip).is_none());
    assert_eq!(height(40, false), ROW);
    assert_eq!(height(40, true), 42. * ROW);
}
