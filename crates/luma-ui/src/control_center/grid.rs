use super::{CONTROL_CENTER_PAD_DIP as PAD, RectF};
use std::collections::BTreeMap;
pub type Saved = BTreeMap<String, [u8; 5]>;
pub const BASE: usize = 12;
pub const MAX: usize = 28;
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Cell {
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub h: u8,
    pub style: u8,
}
impl Cell {
    pub fn small(self) -> bool {
        self.w == 1 && self.h == 1
    }
    pub fn vertical(self) -> bool {
        self.h > self.w
    }
    pub fn fill(self) -> bool {
        self.style & 1 != 0
    }
    pub fn bytes(self) -> [u8; 5] {
        [self.x, self.y, self.w, self.h, self.style]
    }
    fn overlaps(self, b: Self) -> bool {
        self.w > 0
            && b.w > 0
            && self.x < b.x + b.w
            && b.x < self.x + self.w
            && self.y < b.y + b.h
            && b.y < self.y + self.h
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Board {
    pub cells: [Cell; MAX],
    pub cols: u8,
    pub pitch: f32,
    pub rows: u8,
    pub auto: bool,
}
impl Board {
    pub fn resolve(
        width: f32,
        ids: &[String],
        devices: &[String],
        saved: &Saved,
        sizes: [u8; 12],
        modules: u8,
        auto: bool,
    ) -> Self {
        let cols = super::ControlLayout::quick_columns(width) as u8;
        let mut b = Self {
            cols,
            pitch: (width - 2. * PAD + 8.) / cols as f32,
            auto,
            ..Default::default()
        };
        let n = ids.len().min(BASE);
        let cut = match (modules >> 2) & 3 {
            1 => 0,
            2 => n,
            _ => 2.min(n),
        };
        let mut dev: Vec<_> = (BASE..BASE + devices.len().min(MAX - BASE)).collect();
        if modules & 2 != 0 && !dev.is_empty() {
            dev.rotate_right(1);
        }
        let mut pending = Vec::new();
        for i in (0..cut).chain(dev).chain(cut..n) {
            let key = if i < BASE {
                &ids[i]
            } else {
                &devices[i - BASE]
            };
            let default = if i >= BASE {
                4
            } else {
                match super::ControlLayout::size(sizes, i) {
                    1 => 1,
                    2 => 2,
                    _ => 4,
                }
            };
            let raw = saved.get(key);
            let preset=if i<BASE{None}else if key=="volume"{saved.get("volume.default")}else{saved.get("brightness.default")};
            let [x, y, w, h, style] = raw.or(preset).copied().unwrap_or([0, 0, default, 1, 0]);
            if style & 2 != 0 && i >= BASE {
                continue;
            }
            let w = w.clamp(1, cols);
            let c = Cell {
                x: x.min(cols - w),
                y: y.min(112),
                w,
                h: h.clamp(1, 4),
                style: style & 1,
            };
            if raw.is_some() && !auto && b.free(c) {
                b.put(i, c)
            } else {
                pending.push((i, c));
            }
        }
        if auto {
            pending.sort_by_key(|(i, c)| {
                let key = if *i < BASE {
                    &ids[*i]
                } else {
                    &devices[*i - BASE]
                };
                (!saved.contains_key(key), c.y, c.x)
            });
        }
        for (i, c) in pending {
            b.insert(i, c);
        }
        b
    }
    fn put(&mut self, i: usize, c: Cell) {
        self.cells[i] = c;
        self.rows = self.rows.max(c.y + c.h);
    }
    fn free(&self, c: Cell) -> bool {
        !self.cells.iter().any(|other| other.overlaps(c))
    }
    fn insert(&mut self, i: usize, mut c: Cell) {
        for y in 0..=self.rows {
            for x in 0..=self.cols - c.w {
                c.x = x;
                c.y = y;
                if self.free(c) {
                    self.put(i, c);
                    return;
                }
            }
        }
    }
    pub fn height(self) -> f32 {
        self.rows as f32 * self.pitch
    }
    pub fn rect(self, i: usize) -> RectF {
        let c = self.cells.get(i).copied().unwrap_or_default();
        RectF::new(
            PAD + c.x as f32 * self.pitch,
            c.y as f32 * self.pitch,
            (c.w as f32 * self.pitch - 8.).max(0.),
            (c.h as f32 * self.pitch - 8.).max(0.),
        )
    }
    pub fn changed(self, i: usize, dx: f32, dy: f32, resize: bool) -> Self {
        let mut c = self.cells[i];
        if c.w == 0 {
            return self;
        }
        let x = (dx / self.pitch).round() as i32;
        let y = (dy / self.pitch).round() as i32;
        if resize {
            c.w = (c.w as i32 + x).clamp(1, self.cols as i32) as u8;
            c.x = c.x.min(self.cols - c.w);
            c.h = (c.h as i32 + y).clamp(1, 4) as u8
        } else {
            c.x = (c.x as i32 + x).clamp(0, (self.cols - c.w) as i32) as u8;
            c.y = (c.y as i32 + y).clamp(0, self.rows.min(112) as i32) as u8
        }
        self.place(i, c)
    }
    pub fn place(mut self, i: usize, c: Cell) -> Self {
        let old = self.cells[i];
        let mut displaced = vec![];
        for (j, b) in self.cells.iter_mut().enumerate() {
            if j != i && b.overlaps(c) {
                displaced.push((j, *b));
                *b = Cell::default()
            }
        }
        self.cells[i] = c;
        self.rows = self.cells.iter().map(|k| k.y + k.h).max().unwrap_or(0);
        for (j, d) in displaced {
            let swap = Cell {
                x: old.x,
                y: old.y,
                ..d
            };
            if swap.x + swap.w <= self.cols && self.free(swap) {
                self.put(j, swap)
            } else {
                self.insert(j, d)
            }
        }
        self
    }
    pub fn store(&self, ids: &[String], dev: &[String], saved: &mut Saved) {
        for (i, id) in ids
            .iter()
            .take(BASE)
            .enumerate()
            .chain(dev.iter().enumerate().map(|(i, id)| (i + BASE, id)))
        {
            if let Some(c) = self.cells.get(i)
                && c.w > 0
            {
                saved.insert(id.clone(), c.bytes());
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_cards_and_holes() {
        let ids = vec!["wifi".into(), "bt".into()];
        let dev = vec!["a".into(), "b".into(), "volume".into()];
        let mut s = Saved::new();
        let make = |s: &Saved, a| Board::resolve(372., &ids, &dev, s, [0; 12], 0, a);
        let b = make(&s, false);
        assert_eq!(b.cells[0].w, 2);
        assert_eq!(b.cells[14].y, 3);
        let b = b.changed(12, -3. * b.pitch, 2. * b.pitch, true);
        assert!(b.cells[12].vertical());
        b.store(&ids, &dev, &mut s);
        assert_eq!(make(&s, false).cells, b.cells);
        s.get_mut("a").unwrap()[4] = 2;
        assert_eq!(make(&s, false).cells[14], b.cells[14]);
        assert!(make(&s, true).rows < make(&s, false).rows);
    }
    #[test]
    fn every_span_is_selectable() {
        let ids = vec!["a".into()];
        let dev = vec!["vol".into()];
        let b = Board::resolve(372., &ids, &dev, &Saved::new(), [0; 12], 0, false);
        for w in 1..=4 {
            for h in 1..=4 {
                let r = b.changed(12, (w - 4) as f32 * b.pitch, (h - 1) as f32 * b.pitch, true);
                assert_eq!((r.cells[12].w, r.cells[12].h), (w as u8, h as u8));
                assert!(!r.cells[12].overlaps(r.cells[0]));
            }
        }
    }
}
