use crate::{ButtonTone, LumaCanvas, LumaPalette, RectF, TextStyle};

pub fn next_page(page: u16, count: u32, delta: i32) -> Option<u16> {
    let next = u16::try_from(i32::from(page).checked_add(delta)?).ok()?;
    (u32::from(next) < count && next != page).then_some(next)
}
pub fn pager(
    c: &LumaCanvas,
    l: f32,
    r: f32,
    y: f32,
    page: u16,
    count: u32,
    mouse: (f32, f32),
) -> Vec<(RectF, i32)> {
    let pal = LumaPalette::dark();
    let mut active = Vec::new();
    let width = if r - l < 220. { 34. } else { 62. };
    for (d, x, name) in [(-1, l, "上一页"), (1, r - width, "下一页")] {
        let rect = RectF::new(x, y, width, 28.);
        let enabled = next_page(page, count, d).is_some();
        let title = if width >= 60. {
            name
        } else if d == -1 {
            "‹"
        } else {
            "›"
        };
        c.draw_button(
            rect,
            title,
            ButtonTone::Secondary,
            &pal,
            (enabled && rect.contains(mouse.0, mouse.1)) as u8 as f32,
            0.,
            if enabled { 1. } else { 0.36 },
        );
        if enabled {
            active.push((rect, d))
        }
    }
    let label = format!("{} / {}", u32::from(page) + 1, count);
    c.draw_text_vcenter(
        &label,
        RectF::new(
            ((l + r) * 0.5 - label.len() as f32 * 3.3).max(l + width + 2.),
            y,
            (r - l - 2. * width - 4.).max(0.),
            28.,
        ),
        TextStyle::Caption,
        pal.text_secondary,
    );
    active
}
#[test]
fn page_boundaries_do_not_clear_the_document() {
    assert_eq!(next_page(0, 2, -1), None);
    assert_eq!(next_page(0, 2, 1), Some(1));
    assert_eq!(next_page(1, 2, 1), None);
    assert_eq!(next_page(u16::MAX, 100000, 1), None);
}
