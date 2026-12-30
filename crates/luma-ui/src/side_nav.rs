//! Shared left sidebar navigation row (`luma-ui::side_nav`).
//!
//! One reusable row for icon + label navigation in Luma app sidebars: owns the
//! row geometry, viewport clipping, hit rect, hover spring and pressed offset.

use crate::click_feedback::ClickSurface;
use crate::icons::LumaIcon;
use crate::motion::{SpringValue, effective_motion_level};
use crate::widgets::RectF;

pub const SIDE_NAV_ROW_RADIUS: f32 = 6.0;
pub const SIDE_NAV_ROW_HEIGHT: f32 = 24.0;
pub const SIDE_NAV_ROW_STRIDE: f32 = 26.0;
/// 中途反向沿用当前高度，保留收起末帧。
#[derive(Debug)]
pub struct Folds<K>(std::collections::HashMap<K, shell_core::anim::TimedAnim>);
impl<K> Default for Folds<K>{fn default()->Self{Self(Default::default())}}
impl<K: Eq + std::hash::Hash> Folds<K> {
    pub fn set(&mut self, key: K, open: bool, animate: bool) {
        if !animate { self.0.remove(&key); return; }
        let a = self.0.entry(key).or_insert_with(|| shell_core::anim::TimedAnim::new(if open {0.} else {1.}));
        a.animate_to(if open {1.} else {0.}, if open {205.} else {175.}, false);
    }
    pub fn amount(&self, key:&K, open:bool)->f32 {
        self.0.get(key).map_or(if open {1.} else {0.}, |a|a.value.clamp(0.,1.))
    }
    pub fn tick(&mut self, dt:f32)->bool {
        let painted = !self.0.is_empty();
        self.0.retain(|_,a| a.step(dt));
        painted
    }
    pub fn active(&self)->bool { !self.0.is_empty() }
    pub fn snap(&mut self) { self.0.clear(); }
}

#[derive(Clone, Copy)]
pub struct TreeRow {
    pub bounds:RectF,
    pub hit:RectF,
    pub split:f32,
}
impl TreeRow {
    pub fn new(y:f32,width:f32,depth:usize,clip:RectF)->Option<Self>{
        let x=8.+(depth as f32*14.).min((width-102.).max(0.));
        let bounds=RectF::new(x,y,(width-x-8.).max(0.),24.);
        let hit=SideNavRow::visible_rect(bounds,clip)?;
        Some(Self{bounds,hit,split:(x+19.).min(hit.right())})
    }
}
#[cfg(windows)]
impl crate::LumaCanvas {
    pub fn draw_disclosure(&self,x:f32,y:f32,t:f32,color:crate::Rgba) {
        let (s,c)=(t.clamp(0.,1.)*std::f32::consts::FRAC_PI_2).sin_cos();
        for y0 in [-3.2,3.2] {
            self.draw_line(x-1.6*c-y0*s,y-1.6*s+y0*c,x+1.6*c,y+1.6*s,1.35,color);
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw_tree_row(&self,row:TreeRow,label:&str,image:Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
        glyph:LumaIcon,progress:Option<f32>,pending:bool,selected:bool,hover:f32,press:f32,p:&crate::LumaPalette,alpha:f32) {
        self.push_clip(row.hit);
        let r=row.bounds;
        self.draw_file_row(r,SIDE_NAV_ROW_RADIUS,p,selected,hover,false,alpha);
        self.fill_rounded(r,SIDE_NAV_ROW_RADIUS,p.text_primary.with_alpha(0.09*press*alpha));
        let cy=r.y+12.;
        let fg=p.text_secondary.lerp(p.text_primary,hover).mul_alpha(alpha);
        if pending {
            self.draw_text_centered("…",RectF::new(r.x,cy-11.,18.,19.),crate::TextStyle::Caption,fg);
        } else if let Some(t)=progress {
            self.draw_disclosure(r.x+9.,cy,t,fg);
        }
        if let Some(img)=image {
            self.draw_bitmap(img,RectF::new(row.split+1.,cy-8.,16.,16.),alpha);
        }else{
            self.draw_luma_icon(glyph,row.split+9.,cy,16.,fg);
        }
        let text=RectF::new(row.split+22.,cy-11.,(r.right()-row.split-26.).max(0.),22.);
        self.draw_text_vcenter(&self.fit_label(label,text.w,crate::TextStyle::Caption),text,crate::TextStyle::Caption,p.text_primary.mul_alpha(alpha));
        self.pop_clip();
    }
}
/// 子树以自身可见高度参与父级布局，收起时行位置与指针命中共用裁剪区。
pub struct TreeBranch<'a>{
    pub items:&'a [(String,String)],
    pub children:Vec<(usize,TreeBranch<'a>)>,
    pub amount:f32,
    pub height:f32,
}
impl<'a> TreeBranch<'a>{
    pub fn new(items:&'a [(String,String)],children:Vec<(usize,Self)>,amount:f32)->Self{
        let amount=amount.clamp(0.,1.);
        let height=(items.len() as f32*25.+children.iter().map(|(_,c)|c.height).sum::<f32>())*amount;
        Self{items,children,amount,height}
    }
    pub fn visit(&self,y:f32,depth:usize,clip:RectF,alpha:f32,
        visit:&mut impl FnMut(TreeRow,usize,&str,&str,f32)){
        let end=(y+self.height).min(clip.bottom());
        let start=y.max(clip.y);
        if end<=start{return}
        let clip=RectF::new(clip.x,start,clip.w,end-start);
        let alpha=alpha*self.amount;
        let mut top=y-7.*(1.-self.amount);
        let mut first=0;
        for (last,child) in self.children.iter().map(|(i,c)|(*i+1,Some(c)))
            .chain(std::iter::once((self.items.len(),None))) {
            let begin=first+((start-top).max(0.)/25.).floor() as usize;
            for i in begin..last {
                let row_y=top+(i-first) as f32*25.;
                if row_y>=end{return}
                if let Some(r)=TreeRow::new(row_y,clip.w,depth,clip) {
                    let (label,path)=&self.items[i];
                    visit(r,depth,label,path,alpha);
                }
            }
            top+=(last-first) as f32*25.;
            first=last;
            if let Some(child)=child {
                child.visit(top,depth+1,clip,alpha,visit);
                top+=child.height;
            }
            if top>=end {return}
        }
    }
}
const ICON_CENTER_X: f32 = 14.0;
const ICON_SIZE: f32 = 16.0;
const LABEL_OFFSET_X: f32 = 28.0;
const LABEL_RIGHT_INSET: f32 = 2.0;

#[derive(Debug, Clone, Copy)]
pub struct SideNavRowSpec<'a> {
    pub label: &'a str,
    pub icon: LumaIcon,
    pub selected: bool,
}

#[derive(Debug, Clone)]
pub struct SideNavRow {
    hover: SpringValue,
    hover_target: bool,
    pressed: bool,
    press: SpringValue,
}

impl Default for SideNavRow {
    fn default() -> Self {
        Self::new()
    }
}

impl SideNavRow {
    pub fn new() -> Self {
        Self {
            hover: SpringValue::snappy(0.0),
            hover_target: false,
            pressed: false,
            press: SpringValue::snappy(0.),
        }
    }

    pub fn set_hover(&mut self, hovered: bool) -> bool {
        if self.hover_target == hovered {
            return false;
        }
        self.hover_target = hovered;
        let target = if hovered { 1.0 } else { 0.0 };
        if effective_motion_level() == 0 {
            self.hover.snap(target);
        } else {
            self.hover.set_target(target);
        }
        true
    }

    pub fn set_pressed(&mut self, pressed: bool) {
        self.pressed = pressed;
        let t=if pressed {1.} else {0.};
        if effective_motion_level()==0 {self.press.snap(t)}else{self.press.set_target(t)}
    }

    pub fn pressed(&self) -> bool {
        self.pressed
    }

    pub fn hover_t(&self) -> f32 {
        self.hover.value.clamp(0.0, 1.0)
    }

    pub fn is_animating(&self) -> bool {
        !self.hover.is_settled() || !self.press.is_settled()
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        if effective_motion_level() == 0 {
            let target = if self.hover_target { 1.0 } else { 0.0 };
            let changed = (self.hover.value - target).abs() > f32::EPSILON || self.hover.velocity != 0.0;
            self.hover.snap(target);
            self.press.snap(if self.pressed {1.}else{0.});
            return changed;
        }
        self.hover.step(dt) | self.press.step(dt)
    }

    /// Intersects the row bounds with the sidebar viewport; `None` when fully clipped.
    pub fn visible_rect(bounds: RectF, viewport: RectF) -> Option<RectF> {
        let left = bounds.x.max(viewport.x);
        let top = bounds.y.max(viewport.y);
        let right = bounds.right().min(viewport.right());
        let bottom = bounds.bottom().min(viewport.bottom());
        if right - left < 0.5 || bottom - top < 0.5 {
            None
        } else {
            Some(RectF::new(left, top, right - left, bottom - top))
        }
    }

    /// Click feedback surface for the currently visible part of the row.
    pub fn click_surface(bounds: RectF, viewport: RectF) -> Option<ClickSurface> {
        Self::visible_rect(bounds, viewport).map(|r| ClickSurface::new(r, SIDE_NAV_ROW_RADIUS))
    }
}

#[cfg(windows)]
pub mod d2d {
    use super::{
        ICON_CENTER_X, ICON_SIZE, LABEL_OFFSET_X, LABEL_RIGHT_INSET, SIDE_NAV_ROW_RADIUS,
        SideNavRow, SideNavRowSpec,
    };
    use crate::theme::LumaPalette;
    use crate::widgets::{RectF, TextStyle, d2d::LumaCanvas};

    impl LumaCanvas {
        /// Draws one sidebar navigation row clipped to `viewport` and returns the hit rect
        /// (the visible intersection), or `None` when the row is fully outside the viewport.
        pub fn draw_side_nav_row(&self,bounds:RectF,viewport:RectF,spec:&SideNavRowSpec<'_>,state:&SideNavRow,palette:&LumaPalette,alpha:f32)->Option<RectF>{
            self.draw_side_nav_row_with_icon(bounds,viewport,spec,state,palette,alpha,None)
        }
        pub fn draw_side_nav_row_with_icon(
            &self,
            bounds: RectF,
            viewport: RectF,
            spec: &SideNavRowSpec<'_>,
            state: &SideNavRow,
            palette: &LumaPalette,
            alpha: f32,
            image:Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
        ) -> Option<RectF> {
            let visible = SideNavRow::visible_rect(bounds, viewport)?;
            self.push_clip(visible);
            self.draw_file_row(bounds, SIDE_NAV_ROW_RADIUS, palette, spec.selected, state.hover_t(), false, alpha);
            self.fill_rounded(bounds,SIDE_NAV_ROW_RADIUS,palette.text_primary.with_alpha(0.09*alpha*state.press.value.clamp(0.,1.)));
            if let Some(image)=image{
                self.draw_bitmap(image,RectF::new(bounds.x+ICON_CENTER_X-8.,bounds.y+bounds.h*0.5-8.,16.,16.),alpha);
            }else{
            let icon_color = if spec.selected{palette.selection_ink()}else{palette.text_secondary}.mul_alpha(alpha);
            self.draw_luma_icon(
                spec.icon,
                bounds.x + ICON_CENTER_X,
                bounds.y + bounds.h * 0.5,
                ICON_SIZE,
                icon_color,
            );
            }
            let label_rect = RectF::new(
                bounds.x + LABEL_OFFSET_X,
                bounds.y,
                (bounds.w - LABEL_OFFSET_X - LABEL_RIGHT_INSET).max(0.0),
                bounds.h,
            );
            let label_color = if spec.selected {
                palette.selection_ink()
            } else {
                palette.text_primary
            };
            self.draw_text_vcenter(spec.label, label_rect, TextStyle::Body, label_color.mul_alpha(alpha));
            self.pop_clip();
            Some(visible)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_tree157_clip_and_rows_share_geometry() {
        let children=vec![("child".into(),"c".into()),("hidden".into(),"h".into())];
        let roots=vec![("root".into(),"a".into()),("other".into(),"b".into())];
        let branch=TreeBranch::new(&roots,vec![(0,TreeBranch::new(&children,vec![],0.35))],1.);
        let mut rows=vec![];
        branch.visit(0.,1,RectF::new(0.,0.,196.,200.),1.,&mut |row,depth,_,path,_|{
            rows.push((path.to_owned(),depth,row.hit.y,row.hit.bottom()));
        });
        assert_eq!(rows,vec![("a".into(),1,0.,24.),("c".into(),2,25.,42.5),("b".into(),1,42.5,66.5)]);
        assert_eq!(branch.height,67.5);
    }

    #[test]
    fn tree157_only_visits_visible_rows_in_large_folder(){
        let items=vec![(String::new(),String::new());10_000];
        let list=TreeBranch::new(&items,vec![],1.);
        let mut n=0;
        list.visit(-245000.,1,RectF::new(0.,0.,160.,50.),1.,&mut |_,_,_,_,_|n+=1);
        assert_eq!(n,2);
    }

    #[test]
    fn visible_rect_clips_to_viewport_and_rejects_offscreen() {
        let viewport = RectF::new(0.0, 118.0, 196.0, 400.0);
        let inside = RectF::new(8.0, 130.0, 180.0, 24.0);
        assert_eq!(SideNavRow::visible_rect(inside, viewport), Some(inside));
        let partial = RectF::new(8.0, 108.0, 180.0, 24.0);
        assert_eq!(SideNavRow::visible_rect(partial, viewport), Some(RectF::new(8.0, 118.0, 180.0, 14.0)));
        let above = RectF::new(8.0, 80.0, 180.0, 24.0);
        assert_eq!(SideNavRow::visible_rect(above, viewport), None);
        let below = RectF::new(8.0, 530.0, 180.0, 24.0);
        assert_eq!(SideNavRow::visible_rect(below, viewport), None);
        assert!(SideNavRow::click_surface(above, viewport).is_none());
        let clipped = SideNavRow::click_surface(partial, viewport).unwrap();
        assert_eq!(clipped.rect, RectF::new(8.0, 118.0, 180.0, 14.0));
    }

    #[test]
    fn hover_spring_targets_and_settles() {
        let mut row = SideNavRow::new();
        assert!(!row.is_animating());
        assert_eq!(row.hover_t(), 0.0);
        assert!(row.set_hover(true));
        assert!(!row.set_hover(true));
        let mut steps = 0;
        while row.tick(1.0 / 60.0) && steps < 600 {
            steps += 1;
        }
        assert!(row.hover_t() > 0.98, "hover={}", row.hover_t());
        assert!(!row.is_animating());
        assert!(row.set_hover(false));
        let mut back = 0;
        while row.tick(1.0 / 60.0) && back < 600 {
            back += 1;
        }
        assert!(row.hover_t() < 0.02, "hover={}", row.hover_t());
        assert!(steps > 0 && back > 0);
    }

    #[test]
    fn pressed_and_selected_are_independent_of_hover() {
        let mut row = SideNavRow::new();
        row.set_pressed(true);
        assert!(row.pressed());
        assert_eq!(row.hover_t(), 0.0);
        let spec = SideNavRowSpec { label: "打印机", icon: LumaIcon::Printer, selected: true };
        assert_eq!(spec.label, "打印机");
        assert!(spec.selected);
        row.set_pressed(false);
        assert!(!row.pressed());
    }
}
