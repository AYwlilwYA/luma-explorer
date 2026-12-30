//! 分栏设备视图的分组、布局、键盘定位和绘制。
use crate::RectF;
use crate::file_grid::GridKey;

#[derive(Clone, Copy, Debug)]
pub struct Section {
    pub label: &'static str,
    pub count: usize,
    pub collapsed: bool,
    pub folders: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Item {
    Heading(Section),
    Folder(usize),
    Drive(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub rect: RectF,
    pub item: Item,
    clip_bottom:f32,
    pub retiring:Option<usize>,
    pub progress:f32,
}

impl Cell {
    pub fn context_zones(self, text_width: f32) -> [RectF; 2] {
        let r = self.rect;
        let folder = matches!(self.item, Item::Folder(_));
        let sz = if folder { 30. } else { 40. };
        let image = RectF::new(r.x + 10., r.y + (r.h - sz) * 0.5, sz, sz);
        let x = image.right() + 10.;
        let w = text_width.min((r.right() - x - 8.).max(0.));
        let label = if folder { RectF::new(x, r.y, w, r.h) }
            else { RectF::new(x, r.y + 5., w, 24.) };
        [image, label]
    }

    pub fn place(mut self, x: f32, y: f32, entrance: f32) -> Self {
        self.rect.x += x;
        self.rect.y += y;
        self.clip_bottom += y;
        if let Item::Drive(i) = self.item {
            let delay = i.min(6) as f32 * 0.06;
            let remaining = ((1. - entrance) / (1. - delay)).clamp(0., 1.);
            self.rect.y += 12. * remaining.powi(3);
        }
        self
    }

    pub fn hit(self, top: f32, bottom: f32) -> Option<RectF> {
        let y = self.rect.y.max(top);
        let h = self.rect.bottom().min(bottom).min(self.clip_bottom) - y;
        (h > 0.).then_some(RectF::new(self.rect.x, y, self.rect.w, h))
    }
}

#[derive(Debug)]
pub struct DeviceGrid {
    pub cells: Vec<Cell>,
    pub height: f32,
    drives: Vec<RectF>,
}

impl DeviceGrid {
    pub fn new(width: f32, sections: impl IntoIterator<Item = Section>) -> Self {
        Self::animated(width,sections,|s| if s.collapsed {0.} else {1.})
    }

    pub fn animated(width:f32, sections:impl IntoIterator<Item=Section>, amount: impl Fn(Section)->f32)->Self{
        let mut retired=0;
        let mut layout = Self { cells: vec![], drives: vec![], height: 6. };
        let available = (width - 32.).max(1.);
        for s in sections {
            if s.count == 0 { continue; }
            let rect = RectF::new(10., layout.height, available, 30.);
            let progress=amount(s).clamp(0.,1.);
            layout.cells.push(Cell { item: Item::Heading(s), rect, clip_bottom:f32::INFINITY, retiring:None, progress });
            layout.height += 34.;
            if !s.collapsed || progress>0. {
                let preferred = if s.folders { 182. } else { 254. };
                let cols = ((available + 8.) / preferred).floor().max(1.) as usize;
                let step = ((available + 8.) / cols as f32).min(preferred + 46.);
                let h = if s.folders { 52. } else { 80. };
                let clip_bottom=layout.height + s.count.div_ceil(cols) as f32 * h * progress;
                for i in 0..s.count {
                    let rect = RectF::new(10. + (i % cols) as f32 * step,
                        layout.height + (i / cols) as f32 * h, (step - 8.).max(1.), h - 6.);
                    let item = if s.folders { Item::Folder(i) } else if s.collapsed { Item::Drive(i) } else {
                        layout.drives.push(rect);
                        Item::Drive(layout.drives.len() - 1)
                    };
                    layout.cells.push(Cell { item, rect, clip_bottom, retiring:s.collapsed.then_some(retired+i),progress });
                }
                layout.height = clip_bottom;
            }
            if s.collapsed && !s.folders {retired+=s.count;}
            layout.height += 6.;
        }
        layout
    }

    pub fn next(&self, current: Option<usize>, height: f32, key: GridKey) -> Option<usize> {
        if self.drives.is_empty() { return None; }
        let Some(i) = current.filter(|&i| i < self.drives.len()) else { return Some(0); };
        let rect = self.drives[i];
        let delta = match key {
            GridKey::Left => return Some(i.saturating_sub(1)),
            GridKey::Right => return Some((i + 1).min(self.drives.len() - 1)),
            GridKey::Up => -1.,
            GridKey::Down => 1.,
            GridKey::PageUp => -height,
            GridKey::PageDown => height,
        };
        let score = |r: &RectF| ((r.y - rect.y - delta).abs(), (r.x - rect.x).abs());
        self.drives.iter().enumerate().filter(|(_,r)| (r.y - rect.y) * delta > 0.)
            .min_by(|(_,a),(_,b)| score(a).partial_cmp(&score(b)).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(index,_)| index).or(Some(i))
    }

    pub fn reveal(&self, index: usize, scroll: f32, height: f32) -> f32 {
        let Some(r) = self.drives.get(index) else { return scroll; };
        scroll.max(r.bottom() + 4. - height).min(r.y).clamp(0., (self.height - height).max(0.))
    }
}

#[cfg(windows)]
impl Cell {
    pub fn draw(self, c: &crate::LumaCanvas, p: &crate::LumaPalette, name: &str, capacity: &str,
        ratio: Option<f32>, icon: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
        selected: bool, hover: f32, press: f32) {
        let Some(clip)=self.hit(self.rect.y,self.rect.bottom()) else {return};
        c.push_clip(clip);
        self.content(c,p,name,capacity,ratio,icon,selected,hover,press);
        c.pop_clip();
    }

    #[allow(clippy::too_many_arguments)]
    fn content(self,c:&crate::LumaCanvas,p:&crate::LumaPalette,name:&str,capacity:&str,ratio:Option<f32>,
        icon:Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,selected:bool,hover:f32,press:f32) {
        use crate::icons::{LumaIcon, d2d::draw_icon};
        use crate::TextStyle::{Body, Caption};
        let r = self.rect;
        let alpha = if selected { 0.21 } else { 0. } + 0.1 * hover + 0.08*press;
        c.fill_rounded(r, 6., p.accent.with_alpha(alpha));
        c.draw_file_reveal(r, 6., p, hover, 1.);
        if selected { c.stroke_rounded(r, 6., 1., p.accent); }
        if let Item::Heading(s) = self.item {
            c.draw_disclosure(r.x+10.,r.y+15.,self.progress,p.accent);
            let title = format!("{} ({})", s.label, s.count);
            c.draw_text_vcenter(&title, RectF::new(r.x + 22., r.y, (r.w - 24.).max(1.), r.h), Body, p.accent);
            if r.w > 178. { c.draw_line(r.x + 166., r.y + 15., r.right(), r.y + 15., 1., p.card_border_hover); }
            return;
        }
        let folder = matches!(self.item, Item::Folder(_));
        let [image, label] = self.context_zones(f32::MAX);
        let sz = image.w;
        if let Some(icon) = icon {
            c.draw_bitmap(icon, image, 1.);
        } else {
            draw_icon(&c.target, &c.brush, if folder { LumaIcon::Folder } else { LumaIcon::Drive },
                image.x + sz / 2., image.y + sz / 2., sz, p.accent);
        }
        let x = image.right() + 10.;
        let w = r.right() - x - 8.;
        if w < 1. { return; }
        if folder {
            c.draw_text_vcenter(name, label, Body, p.text_primary);
            return;
        }
        c.draw_text_vcenter(name, label, Body, p.text_primary);
        if let Some(f) = ratio {
            let f = f.clamp(0., 1.);
            c.fill_rounded(RectF::new(x, r.y + 33., w, 9.), 3., p.text_secondary.with_alpha(0.24));
            if f > 0. {
                let color = if f > 0.9 { crate::Rgba::new(0.92, 0.28, 0.28, 1.) } else { p.accent };
                c.fill_rounded(RectF::new(x, r.y + 33., w * f, 9.), 3., color);
            }
        }
        c.draw_text_vcenter(capacity, RectF::new(x, r.y + 45., w, 24.), Caption, p.text_secondary);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree157_reflow_clips_and_keeps_drive_identity(){
        let a=Section{label:"a",count:3,folders:false,collapsed:true};
        let b=Section{label:"b",count:1,folders:false,collapsed:false};
        let make=|k|DeviceGrid::animated(550.,[a,b],|s|if s.collapsed{k}else{1.});
        let half=make(0.25);
        assert_eq!(half.cells[1].retiring,Some(0));
        assert_eq!(half.cells[1].hit(0.,800.).unwrap().h,40.);
        assert!(half.cells[3].hit(0.,800.).is_none());
        assert!(matches!(half.cells[5].item,Item::Drive(0)));
        assert_eq!(half.cells[5].retiring,None);
        assert_eq!(half.drives.len(),1);
        assert_eq!(half.height-make(0.).height,40.);
        assert_eq!(make(1.).height-half.height,120.);
    }

    #[test]
    fn sections_wrap_clip_and_skip_collapsed_drives() {
        let local = Section { label: "设备", count: 3, folders: false, collapsed: false };
        let net = Section { label: "网络", count: 1, ..local };
        let grid = DeviceGrid::new(550., [local, net]);
        assert_eq!(grid.next(Some(1), 120., GridKey::Down), Some(2));
        assert_eq!(grid.next(Some(2), 120., GridKey::Down), Some(3));
        assert!(grid.reveal(3, 0., 120.) > 0.);
        let small = DeviceGrid::new(167., [Section { collapsed: true, ..local }, net]);
        assert_eq!(small.drives.len(), 1);
        assert!(small.cells.iter().all(|c| c.rect.right() < 167.));
        let c = small.cells[2].place(0., -20., 1.);
        assert_eq!(c.hit(c.rect.y + 5., 400.).unwrap().h, c.rect.h - 5.);
        assert!(c.hit(300., 400.).is_none());
    }
}
