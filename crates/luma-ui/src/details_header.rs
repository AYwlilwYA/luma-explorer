use crate::RectF;

#[derive(Debug, Clone)]
pub struct Column {
    pub id: String,
    pub title: String,
    pub rect: RectF,
}

#[derive(Debug, Clone)]
struct Press {
    columns: Vec<Column>,
    from: usize,
    dest: usize,
    down: f32,
    x: f32,
    dragging: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Header {
    press: Option<Press>,
    shifts: Vec<(String, f32, f32)>,
}

#[derive(Debug, PartialEq)]
pub enum Release {
    Sort,
    Reorder(Vec<String>),
    Cancel,
}

impl Header {
    pub fn press(&mut self, columns: &[Column], x: f32, y: f32) -> bool {
        let Some(from) = columns.iter().position(|c| c.rect.contains(x, y)) else {
            return false;
        };
        self.shifts.clear();
        self.press = Some(Press {
            columns: columns.to_vec(),
            from,
            dest: from,
            down: x,
            x,
            dragging: false,
        });
        true
    }

    pub fn held(&self) -> bool {
        self.press.is_some()
    }
    pub fn animating(&self) -> bool {
        self.shifts.iter().any(|s| s.1 != s.2)
    }
    pub fn cancel(&mut self) -> bool {
        if self.press.take().is_none() {
            return false;
        }
        self.shifts.clear();
        true
    }

    pub fn update(&mut self, x: f32, motion: bool) {
        let Some(p) = &mut self.press else { return };
        p.x = x;
        if !p.dragging && (p.x - p.down).abs() < 5. {
            return;
        }
        p.dragging = true;
        let dest = p
            .columns
            .iter()
            .enumerate()
            .filter(|(i, c)| *i != p.from && x > c.rect.x + c.rect.w * 0.5)
            .count();
        if dest == p.dest {
            return;
        }
        p.dest = dest;
        let width = p.columns[p.from].rect.w;
        for (i, col) in p.columns.iter().enumerate() {
            if i == p.from {
                continue;
            }
            let target = if i < p.from && i >= dest {
                width
            } else if i > p.from && i <= dest {
                -width
            } else {
                0.
            };
            let prev = self
                .shifts
                .iter()
                .find(|s| s.0 == col.id)
                .map_or(0., |s| s.1);
            self.shifts.retain(|s| s.0 != col.id);
            self.shifts
                .push((col.id.clone(), if motion { prev } else { target }, target));
        }
    }

    pub fn release(&mut self, x: f32, y: f32, motion: bool) -> Release {
        self.update(x, motion);
        let Some(mut p) = self.press.take() else {
            return Release::Cancel;
        };
        let source = &p.columns[p.from];
        if !p.dragging {
            return if source.rect.contains(x, y) {
                Release::Sort
            } else {
                Release::Cancel
            };
        }
        let id = source.id.clone();
        let start = source.rect.x;
        let dest = if p.dest > p.from {
            p.columns[p.dest].rect.right() - source.rect.w
        } else {
            p.columns[p.dest].rect.x
        };
        for (_, offset, target) in &mut self.shifts {
            *offset -= *target;
            *target = 0.;
        }
        self.shifts.push((id, start + x - p.down - dest, 0.));
        if !motion {
            self.shifts.clear()
        }
        if p.dest == p.from {
            return Release::Cancel;
        }
        let item = p.columns.remove(p.from);
        p.columns.insert(p.dest, item);
        Release::Reorder(p.columns.into_iter().map(|c| c.id).collect())
    }

    pub fn snap(&mut self) {
        for (_, offset, target) in &mut self.shifts {
            *offset = *target;
        }
        if !self.held() {
            self.shifts.clear();
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut repaint = false;
        for (_, offset, target) in &mut self.shifts {
            if *offset != *target {
                *offset += (*target - *offset) * (1. - (-32. * dt).exp());
                if (*target - *offset).abs() < 0.35 {
                    *offset = *target
                }
                repaint = true;
            }
        }
        if !self.held() && !repaint {
            self.shifts.clear();
        }
        repaint
    }

    #[cfg(windows)]
    pub fn draw(
        &self,
        canvas: &crate::LumaCanvas,
        cols: &[Column],
        pointer: (f32, f32),
        pressed: bool,
        p: &crate::LumaPalette,
    ) {
        use crate::TextStyle;
        let moving = self.press.as_ref().filter(|a| a.dragging);
        let paint = |col: &Column, dx: f32, ghost: bool| {
            let mut r = col.rect;
            r.x += dx;
            let over = moving.is_none() && r.contains(pointer.0, pointer.1);
            if ghost {
                canvas.fill_rounded(r.inset(0., 1.), 5., p.window_bg.with_alpha(0.97));
                canvas.fill_rounded(r.inset(0., 1.), 5., p.accent.with_alpha(0.18));
                canvas.stroke_rounded(r.inset(0.6, 1.5), 5., 1., p.accent);
            } else if over {
                canvas.fill_rounded(
                    r.inset(1., 1.),
                    4.,
                    p.accent.with_alpha(if pressed { 0.19 } else { 0.09 }),
                );
            }
            let edge = moving.is_none()
                && (pointer.0 - r.right()).abs() <= 5.
                && (r.y..r.bottom()).contains(&pointer.1);
            if !ghost {
                canvas.fill_rounded(
                    RectF::new(
                        r.right() - 1.,
                        r.y + 4.,
                        if edge { 2. } else { 1. },
                        r.h - 8.,
                    ),
                    0.5,
                    if edge { p.accent } else { p.card_border },
                );
            }
            canvas.draw_text(
                &col.title,
                r.inset(9., 6.),
                TextStyle::Caption,
                if ghost || over {
                    p.text_primary
                } else {
                    p.text_secondary
                },
            );
        };
        for col in cols {
            if moving.is_some_and(|d| d.columns[d.from].id == col.id) {
                continue;
            }
            paint(
                col,
                self.shifts
                    .iter()
                    .find(|s| s.0 == col.id)
                    .map_or(0., |s| s.1),
                false,
            );
        }
        if let Some(d) = moving {
            let c = &d.columns[d.from];
            let to = d.columns[d.dest].rect;
            let dx = if d.dest > d.from {
                to.right() - c.rect.w
            } else {
                to.x
            };
            canvas.fill_rounded(
                RectF::new(dx, to.y + 2., c.rect.w, to.h - 4.),
                4.,
                p.accent.with_alpha(0.08),
            );
            paint(c, d.x - d.down, true);
            canvas.fill_rounded(RectF::new(dx - 1., to.y + 1., 2., to.h - 2.), 1., p.accent);
        }
    }
}

#[test]
fn header_distinguishes_sort_cancel_move_and_return() {
    let cols: Vec<_> = (0..3)
        .map(|i| Column {
            id: i.to_string(),
            title: String::new(),
            rect: RectF::new(i as f32 * 80., 0., 80., 28.),
        })
        .collect();
    let mut h = Header::default();
    assert!(h.press(&cols, 30., 10.));
    assert_eq!(h.release(31., 10., true), Release::Sort);
    assert!(h.press(&cols, 30., 10.));
    h.update(220., true);
    assert!(h.tick(0.016));
    assert_eq!(
        h.release(220., 10., true),
        Release::Reorder(vec!["1".into(), "2".into(), "0".into()])
    );
    for _ in 0..40 {
        h.tick(0.016);
    }
    assert!(!h.animating());
    h.press(&cols, 190., 10.);
    h.update(20., false);
    assert_eq!(h.release(190., 10., false), Release::Cancel);
    assert!(!h.animating());
    h.press(&cols, 170., 10.);
    assert!(h.cancel());
    assert_eq!(h.release(10., 10., true), Release::Cancel);
}

// 将文件名和复选框限制在可见的名称列内。
pub fn row_zones(
    row: RectF,
    left: f32,
    right: f32,
    text_end: f32,
    checkbox: bool,
) -> (Option<RectF>, Option<RectF>) {
    let clip = |l: f32, r: f32| {
        let x = l.max(row.x);
        let w = r.min(row.right()).min(right) - x;
        (w > 0.).then(|| RectF::new(x, row.y, w, row.h))
    };
    let check = if checkbox {
        clip(left + 4., left + 28.)
    } else {
        None
    };
    let name = clip(left + if checkbox { 28. } else { 6. }, text_end + 3.);
    (check, name)
}

#[test]
fn row_name_tracks_reordered_and_scrolled_header() {
    let row = RectF::new(10., 20., 500., 30.);
    let (box_rect, name) = row_zones(row, 210., 410., 312., true);
    assert!(box_rect.unwrap().contains(224., 26.));
    let r = name.unwrap();
    assert!(r.contains(245., 30.) && !r.contains(200., 30.) && !r.contains(340., 30.));
    assert!(row_zones(row, -100., -1., 80., true).1.is_none());
}
