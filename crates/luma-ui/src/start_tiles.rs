use crate::{RectF, Rgba};

pub const GAP: f32 = 4.;

pub fn layout(wide: impl Iterator<Item = bool>, x: f32, y: f32, width: f32) -> Vec<RectF> {
    grid(wide.map(|b| if b {(2,1)} else {(1,1)}),x,y,width)
}

pub fn grid(spans: impl Iterator<Item=(u8,u8)>, x:f32,y:f32,width:f32)->Vec<RectF>{
    let pitch=(width+GAP)/4.;
    let mut rows=Vec::<u8>::new();
    let mut cursor=0;
    spans.map(|(w,h)|{
        let (w,h)=(w.clamp(1,4) as usize,h.clamp(1,4) as usize);
        loop {
            let (col,row)=(cursor%4,cursor/4);
            cursor+=1;
            if col+w>4 {continue}
            let mask=((1u8<<w)-1)<<col;
            if rows.len()<row+h {rows.resize(row+h,0);}
            if rows[row..row+h].iter().any(|v|v&mask!=0){continue}
            for v in &mut rows[row..row+h] {*v|=mask;}
            break RectF::new(x+pitch*col as f32,y+pitch*row as f32,pitch*w as f32-GAP,pitch*h as f32-GAP)
        }
    }).collect()
}

#[derive(Default)]
pub struct TileEditor {
    pub selected:Option<usize>,
    pub grip:crate::grid_resize::GripSlots,
    drag:Option<(f32,f32,(u8,u8),f32)>,
    pub preview:Option<(u8,u8)>,
    pub previous:Vec<RectF>,
    pub progress:f32,
    phase:crate::grid_resize::Grip,
}
impl TileEditor {
    pub fn select(&mut self, next:Option<usize>) {
        self.drag=None;
        self.preview=None;
        self.previous.clear();
        self.selected=next;
        self.grip.select(next);
    }
    pub fn begin(&mut self,r:RectF,x:f32,y:f32,span:(u8,u8))->bool {
        if self.selected.is_none()||!r.contains(x,y)||x<r.right()-25.||y<r.bottom()-25. {return false}
        self.drag=Some((x,y,span,(r.w+GAP)/span.0.max(1) as f32));
        self.grip.press();self.preview=Some(span);
        true
    }
    pub fn dragging(&self)->bool{self.drag.is_some()}
    pub fn update(&mut self,x:f32,y:f32)->bool{
        let Some((ox,oy,(w,h),pitch))=self.drag else{return false};
        let width=w as i32+crate::grid_resize::steps(x-ox,pitch);
        let height=h as i32+crate::grid_resize::steps(y-oy,pitch);
        let valid=(1..=4).contains(&width)&&(1..=4).contains(&height);
        let (pw,ph)=self.preview.unwrap_or((w,h));
        self.grip.drag(x-ox-(pw as f32-w as f32)*pitch,y-oy-(ph as f32-h as f32)*pitch,valid);
        if !valid {return false}
        let next=(width as u8,height as u8);
        if self.preview==Some(next){return false}
        self.preview=Some(next);
        self.progress=0.;
        self.phase.transition(RectF::default(),RectF::new(1.,0.,0.,0.));
        true
    }
    pub fn tick(&mut self,dt:f32)->bool{
        self.grip.select(self.selected);
        let active=self.grip.tick(dt);
        if self.previous.is_empty(){return active}
        self.phase.tick(dt);
        self.progress=self.phase.rect(RectF::new(1.,0.,0.,0.)).x;
        if self.progress==1. {self.previous.clear();}
        true
    }
    pub fn finish(&mut self)->Option<(usize,(u8,u8))>{
        self.drag.take()?; self.grip.release();
        Some((self.selected?,self.preview.take()?))
    }
}

fn surface(base: Rgba, hover: f32, press: f32) -> Rgba {
    base.lerp(Rgba::new(1.,1.,1.,1.),hover*0.055).lerp(Rgba::new(0.,0.,0.,1.),press*0.12).with_alpha(0.90)
}

#[cfg(windows)]
impl crate::LumaCanvas {
    #[allow(clippy::too_many_arguments)]
    pub fn draw_start_tile(
        &self,
        rect: RectF,
        title: &str,
        palette: &crate::LumaPalette,
        hover: f32,
        press: f32,
        alpha: f32,
        icon: impl FnOnce(RectF) -> bool,
    ) {
        self.with_press(rect,press,||{
        let white = palette.text_primary.mul_alpha(alpha);
        self.push_clip(rect);
        self.fill_rounded(rect, 7., surface(palette.card_bg, hover, press).mul_alpha(alpha));
        self.draw_proximity_reveal(rect, 7., palette, alpha, false);
        if hover > 0.001 {
            self.stroke_rounded(rect, 7., 1., white.mul_alpha(0.10 * hover));
        }
        let side = (rect.h.min(rect.w) * 0.38).min(44.);
        let dst = RectF::new(
            (rect.x + (rect.w - side) / 2.).round(),
            (rect.y + (rect.h - side) / 2. - 5.).round(),
            side.round(),
            side.round(),
        );
        if !icon(dst) {
            use crate::icons::LumaIcon;
            let glyph = match title {
                "控制中心" => LumaIcon::ControlCenter,
                "Luma 设置" => LumaIcon::Settings,
                "Windows 设置" => LumaIcon::Monitor,
                _ => LumaIcon::ViewGrid,
            };
            self.draw_flat_symbol(dst, glyph, white);
        }
        self.draw_text_vcenter(
            &self.fit_label(title, (rect.w-25.).max(0.), crate::TextStyle::Caption),
            RectF::new(
                rect.x + 8.,
                rect.y + rect.h - 25.,
                (rect.w - 16.).max(0.),
                20.,
            ),
            crate::TextStyle::Caption,
            white,
        );
        self.pop_clip();
        });
    }

    pub fn draw_tile_scroll(&self, view: RectF, offset: f32, max: f32, p: &crate::LumaPalette) {
        if max <= 0. || view.h <= 0. {
            return;
        }
        let h = (view.h * view.h / (view.h + max)).max(18.).min(view.h);
        let y = view.y + (view.h - h) * (offset / max).clamp(0., 1.);
        self.fill_rounded(
            RectF::new(view.right() - 3., y, 3., h),
            1.5,
            p.text_secondary.with_alpha(0.78),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discrete_span_and_bounds() {
        let mut e=TileEditor::default();
        e.selected=Some(1);
        assert!(e.begin(RectF::new(0.,0.,96.,96.),90.,90.,(1,1)));
        assert!(!e.update(135.,90.));
        assert!(e.update(146.,190.));
        assert!(!e.update(490.,190.));
        assert_eq!(e.finish(),Some((1,(2,2))));
        for _ in 0..60{e.tick(0.016);}
        e.select(None);
        assert!(e.grip.paint(1).is_some());
        assert!(!e.begin(RectF::new(0.,0.,96.,96.),90.,90.,(1,1)));
        for _ in 0..60{e.tick(0.016);}
        assert!(e.grip.paint(1).is_none());
        let r=grid([(2,2),(2,1),(2,3),(1,1)].into_iter(),0.,0.,396.);
        for (i,a) in r.iter().enumerate(){
            for b in &r[..i]{assert!(a.x>=b.right()||a.right()<=b.x||a.y>=b.bottom()||a.bottom()<=b.y);}
        }
    }
    #[test]
    fn squares_and_double_width_tiles_wrap_without_dangling_hits() {
        let tiles = layout([false, true, true, false, false].into_iter(), 10., 0., 460.);
        assert_eq!(tiles[0].w, tiles[0].h);
        assert_eq!(tiles[1].w, tiles[0].w * 2. + GAP);
        assert_eq!(tiles[2].x, 10.);
        assert_eq!(tiles[2].y, tiles[0].h + GAP);
        assert_eq!(tiles[4].right(), 470.);
        assert_eq!(tiles[1].x, tiles[0].right() + GAP);
    }

    #[test]
    fn tiles_keep_neutral_surfaces_and_press_contrast() {
        let gray=Rgba::from_u8(34,34,38,255);
        let base=surface(gray,0.,0.);
        assert!(base.a<1. && base.a>0.8);
        assert!(base.r<surface(gray,1.,0.).r && base.r>surface(gray,0.,1.).r);
    }
}
