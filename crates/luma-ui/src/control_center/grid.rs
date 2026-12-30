use super::{CONTROL_CENTER_PAD_DIP as PAD, RectF};
use std::collections::BTreeMap;
pub type Saved = BTreeMap<String, [u8; 5]>;
pub const BASE: usize = shell_core::CC_TILE_COUNT;
pub const MAX: usize = BASE+16;
/// 仅展示合适的行列组合，其余尺寸仍能通过把手设置。
pub fn recommendations(id:&str)->&'static [(u8,u8);3] {
    if id=="volume" || id=="brightness" || id.starts_with("brightness:") {
        &[(1,4),(1,2),(2,1)]
    } else if super::tile_has_subpage(id) {
        &[(1,2),(2,2),(1,1)]
    } else {
        &[(1,1),(1,2),(2,2)]
    }
}
pub const MENU_PREFIX: usize = 2 + 3;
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
#[derive(Clone, Copy, Debug)]
pub struct Board {
    pub cells: [Cell; MAX],
    pub split: [bool; BASE],
    pub frames: [Option<RectF>; MAX],
    pub cols: u8,
    pub pitch: f32,
    pub rows: u8,
    pub auto: bool,
}
impl Default for Board {
    fn default()->Self {
        Self{cells:[Cell::default();MAX],split:[false;BASE],frames:[None;MAX],cols:0,pitch:0.,rows:0,auto:false}
    }
}
impl Board {
    pub fn resolve(
        width: f32,
        ids: &[String],
        devices: &[String],
        saved: &Saved,
        sizes: [u8; BASE],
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
        for (flag,id) in b.split.iter_mut().zip(ids) {
            *flag=super::tile_has_subpage(id);
        }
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
        // 仅平衡未自定义的末行，用户摆过的空格保持原样。
        if saved.is_empty() && cols==4 && n>=8 && sizes[..n].iter().zip(ids).all(|(&v,id)| v==0||v==if matches!(id.as_str(),"wifi"|"bluetooth"){2}else{1}) {
            let (a,z)=(b.cells[n-2],b.cells[n-1]);
            if a.x==0 && z.x==1 && a.w==1 && z.w==1 && a.y==z.y && z.y+1==b.rows
                && b.cells.iter().enumerate().all(|(j,c)|j==n-2||j==n-1||c.w==0||c.y+c.h<=a.y) {
                b.cells[n-2].w=2;
                b.cells[n-1].x=2;
                b.cells[n-1].w=2;
            }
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
    pub fn row_pitch(&self) -> f32 { self.pitch.min(62.) }
    pub fn animate(&mut self, board: &mut crate::LumaReorderBoard, ids: &[String], devices: &[String]) {
        self.frames.fill(None);
        let mut old=std::mem::take(&mut board.active_items);
        let entering=old.is_empty();
        for i in 0..MAX {
            if self.cells[i].w==0 {continue}
            let Some(id)=(if i<BASE {ids.get(i)} else {devices.get(i-BASE)}) else {continue};
            let mut tile=old.iter().position(|t|t.id==*id).map(|j|old.swap_remove(j))
                .unwrap_or_else(||crate::LumaTileItem::new(id,"","",crate::Rgba::from_u8(0,0,0,0)));
            let r=self.rect(i);
            if !entering && !tile.initialized {
                // 新卡从目标中心附近展开，不从左上角穿过其它卡。
                tile.fly_rect(r.inset(r.w*0.09,r.h*0.09).translate(0.,8.));
            }
            self.frames[i]=Some(tile.fly_rect(r));
            board.active_items.push(tile);
        }
    }
    pub fn height(self) -> f32 {
        self.frames.iter().flatten().map(|r|r.bottom()+8.).reduce(f32::max)
            .unwrap_or(self.rows as f32*self.row_pitch())
    }
    pub fn rect(self, i: usize) -> RectF {
        if let Some(Some(r))=self.frames.get(i){return *r}
        let c = self.cells.get(i).copied().unwrap_or_default();
        RectF::new(
            PAD + c.x as f32 * self.pitch,
            c.y as f32 * self.row_pitch(),
            (c.w as f32 * self.pitch - 8.).max(0.),
            (c.h as f32 * self.row_pitch() - 8.).max(0.),
        )
    }
    /// 过渡中按当前可用空间排版，手柄的标注仍使用目标格数。
    pub fn presentation(&self, i: usize) -> Cell {
        let mut cell=self.cells.get(i).copied().unwrap_or_default();
        if let Some(Some(r))=self.frames.get(i) {
            cell.w=((r.w+8.)/self.pitch).round().clamp(1.,4.) as u8;
            cell.h=((r.h+8.)/self.row_pitch()).round().clamp(1.,4.) as u8;
        }
        cell
    }
    pub fn changed(self, i: usize, dx: f32, dy: f32, resize: bool) -> Self {
        let mut c = self.cells[i];
        if c.w == 0 {
            return self;
        }
        let x = (dx / self.pitch).round() as i32;
        let y = (dy / self.row_pitch()).round() as i32;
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
        self.frames.fill(None);
        let old = self.cells[i];
        // 向下拉高时逐行推开相交的邻居，避免整行穿过下一排。
        if old.w>0 && c.h>old.h && c.y==old.y {
            let mut next=self;
            next.cells[i]=c;
            let mut order:Vec<_>=(0..MAX).filter(|&j|j!=i && self.cells[j].w>0).collect();
            order.sort_by_key(|&j|self.cells[j].y);
            let mut placed=vec![i];
            for j in order {
                let mut item=next.cells[j];
                for &k in &placed {
                    let above=next.cells[k];
                    if above.overlaps(item) {item.y=above.y+above.h;}
                }
                while item.y<=112 && placed.iter().any(|&k|next.cells[k].overlaps(item)) {
                    item.y+=1;
                }
                if item.y>112 {return self}
                next.cells[j]=item;
                placed.push(j);
            }
            next.rows=next.cells.iter().map(|k|k.y+k.h).max().unwrap_or(0);
            return next
        }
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
        let make = |s: &Saved, a| Board::resolve(372., &ids, &dev, s, [0; BASE], 0, a);
        let b = make(&s, false);
        assert_eq!(b.cells[0].w, 2);
        assert_eq!(b.cells[BASE+2].y, 3);
        let b = b.changed(BASE, -3. * b.pitch, 2. * b.pitch, true);
        assert!(b.cells[BASE].vertical());
        b.store(&ids, &dev, &mut s);
        assert_eq!(make(&s, false).cells, b.cells);
        s.get_mut("a").unwrap()[4] = 2;
        assert_eq!(make(&s, false).cells[BASE+2], b.cells[BASE+2]);
        assert!(make(&s, true).rows < make(&s, false).rows);
    }
    #[test]
    fn resize_tracks_whole_cells_and_reverses_without_jump() {
        let mut nav=super::super::CenterNav::default();
        let ids=vec!["wifi".into(),"bluetooth".into()];
        let devices=vec!["volume".into()];
        let mut motion=crate::LumaReorderBoard::default();
        let b=Board::resolve(372.,&ids,&devices,&Saved::new(),[0; BASE],0,false);
        assert_eq!(b.rect(0).h,54.);
        nav.board=Some(b);
        nav.unlocked=true;
        nav.animate_grid(&mut motion,&ids,&devices);
        for _ in 0..100 {motion.tick(0.016);}
        nav.animate_grid(&mut motion,&ids,&devices);
        let start=nav.board.unwrap().rect(BASE);
        nav.gesture=Some((BASE,0.,0.,true,b));
        nav.grid_move(-30.,20.);
        assert_eq!(nav.board.unwrap().cells,b.cells);
        nav.grid_move(-118.,32.);
        let dest=nav.board.unwrap();
        assert_eq!((dest.cells[BASE].w,dest.cells[BASE].h),(3,2));
        nav.animate_grid(&mut motion,&ids,&devices);
        let drag=nav.board.unwrap().rect(BASE);
        assert_eq!((drag.w,drag.h),(start.w,start.h));
        nav.grid_move(500.,0.);
        assert_eq!(nav.board.unwrap().cells,dest.cells);
        if crate::motion::effective_motion_level()==0{return}
        nav.step(0.016);
        motion.tick(0.016);
        nav.animate_grid(&mut motion,&ids,&devices);
        let mid=nav.board.unwrap().rect(BASE);
        assert!(mid.w<drag.w && mid.w>dest.rect(BASE).w && mid.h>drag.h);
        nav.grid_move(0.,0.);
        nav.animate_grid(&mut motion,&ids,&devices);
        assert_eq!(nav.board.unwrap().rect(BASE),mid);
        for _ in 0..100 {motion.tick(0.016);nav.step(0.016);}
        nav.animate_grid(&mut motion,&ids,&devices);
        assert_eq!(nav.board.unwrap().rect(BASE),b.rect(BASE));
    }
    #[test]
    fn unsaved_last_pair_fills_row_without_rewriting_saved_grid() {
        let ids:Vec<_>=(0..8).map(|i|format!("item{i}")).collect();
        let mut sizes=[1;BASE];sizes[0]=2;sizes[1]=2;
        let mut ids=ids;ids[0]="wifi".into();ids[1]="bluetooth".into();
        let make=|saved:&Saved|Board::resolve(372.,&ids,&[],saved,sizes,0,false);
        let b=make(&Saved::new());
        assert_eq!((b.cells[6].w,b.cells[7].x,b.cells[7].w),(2,2,2));
        let saved=Saved::from([("item7".into(),[1,2,1,1,0])]);
        assert_eq!(make(&saved).cells[7].w,1);
    }
    #[test]
    fn growing_card_preserves_neighbor_order() {
        let ids=vec!["wifi".into(),"bluetooth".into(),"theme".into()];
        let b=Board::resolve(372.,&ids,&["display".into(),"volume".into()],&Saved::new(),[0; BASE],0,false);
        let next=b.place(BASE,Cell{h:2,w:1,..b.cells[BASE]});
        assert_eq!(next.cells[BASE+1].y,3);
        assert_eq!(next.cells[2].y,4);
        assert_eq!(next.cells[1],b.cells[1]);
    }
    #[test]
    fn every_span_is_selectable() {
        let ids = vec!["a".into()];
        let dev = vec!["vol".into()];
        let b = Board::resolve(372., &ids, &dev, &Saved::new(), [0; BASE], 0, false);
        for w in 1..=4 {
            for h in 1..=4 {
                let r = b.changed(BASE, (w - 4) as f32 * b.pitch, (h - 1) as f32 * b.row_pitch(), true);
                assert_eq!((r.cells[BASE].w, r.cells[BASE].h), (w as u8, h as u8));
                assert!(!r.cells[BASE].overlaps(r.cells[0]));
            }
        }
    }
}
