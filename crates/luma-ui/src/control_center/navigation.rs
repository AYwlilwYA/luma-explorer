use super::grid::BASE;
use super::{ControlCenterAction as A, ControlLayout, RectF};
use crate::{LumaScrollBar, ScrollMetrics, SpringValue};

type Target = (A, RectF, f32);

#[derive(Debug, Clone)]
pub struct CenterNav {
    pub board: Option<super::grid::Board>,
    pub adjust: Option<usize>,
    pub grip:crate::grid_resize::GripSlots,
    pub detail: Option<usize>,
    pub(super) detail_phase:SpringValue,
    drag_delta: (f32,f32),
    held_origin: RectF,
    incoming: Vec<(usize,RectF,f32,SpringValue)>,
    pub pool_start: Option<(f32,f32)>,
    pub gesture: Option<(usize,f32,f32,bool,super::grid::Board)>,
    pub sizes: [u8; BASE],
    pub modules: u8,
    pub editing: bool,
    pub unlocked: bool,
    pub gallery: bool,
    pub gallery_frames: [Option<RectF>; 40],
    pub gallery_scroll: SpringValue,
    pub gallery_reveal:SpringValue,
    pub collapsed_height:f32,
    pub positions: Vec<(String, f32, f32)>,
    pub focus: Option<A>,
    pub bar: LumaScrollBar,
    pub audio_unavailable: bool,
    pub media_disabled: [bool; 3],
    position: SpringValue,
    rubber: SpringValue,
}

impl Default for CenterNav {
    fn default() -> Self {
        Self {
            incoming:Vec::new(),held_origin:Default::default(),pool_start:None,drag_delta:(0.,0.),board:None,grip:Default::default(),adjust:None,detail:None,detail_phase:SpringValue::smooth(0.),gesture:None,
            sizes: [0; BASE],
            modules: 0,
            editing: false,
            unlocked: false,
            gallery: false,
            gallery_frames:[None;40],
            gallery_scroll: SpringValue::scroll(0.),
            gallery_reveal:SpringValue::smooth(0.),
            collapsed_height:0.,
            positions: vec![],
            focus: None,
            bar: Default::default(),
            audio_unavailable: false,
            media_disabled: [false; 3],
            position: SpringValue::snappy(0.0),
            rubber: SpringValue::snappy(0.0),
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum KeyAction {
    Activate(A),
    Adjust(A, f32),
    Reorder(usize, usize),
    Handled,
}

pub struct CenterPage {
    pub view: RectF,
    pub max: f32,
    pub offset: f32,
    targets: Vec<Target>,
    gallery: Option<Gallery>,
}

fn in_body(a: A) -> bool {
    matches!(
        a,
        A::LevelPage(Some(_)) | A::CcGridTile(_)
            | A::CcTileArrow(_)
            | A::VolumeSlider(_)
            | A::MonitorBrightnessSlider(_, _)
            | A::ToggleVolumeMute
            | A::OpenVolumeMixer

            | A::EditMoveSliders

            | A::EditCcGridItem(_)
            | A::EditCcPoolItem(_)
    )
}

impl CenterPage {
    pub fn metrics(&self) -> ScrollMetrics {
        ScrollMetrics::vertical(self.view, self.max, self.offset.clamp(0.0, self.max))
    }
    pub(super) fn visible(&self) -> Vec<Target> {
        self.targets
            .iter()
            .copied()
            .filter_map(|(a, mut r, b)| {
                if let Some(g)=self.gallery && matches!(a,A::EditCcPoolItem(_)){
                    let bottom=r.bottom().min(g.view.bottom());
                    r.y=r.y.max(g.view.y);
                    r.h=bottom-r.y;
                }else if in_body(a) {
                    let end = r.bottom().min(self.view.bottom());
                    r.y = r.y.max(self.view.y);
                    r.h = end - r.y;
                }
                (r.h > 0.0 && r.w > 0.0).then_some((a, r, b))
            })
            .collect()
    }
    pub fn focus_rect(&self, focus: Option<A>) -> Option<(RectF, f32)> {
        let a = focus?;
        self.visible()
            .into_iter()
            .find(|t| t.0 == a)
            .map(|(_, r, b)| (r, b))
    }
}

pub(super) fn transition_rect(a:RectF,b:RectF,t:f32)->RectF{
    let t=t.clamp(0.,1.);
    RectF::new(a.x+(b.x-a.x)*t,a.y+(b.y-a.y)*t,a.w+(b.w-a.w)*t,a.h+(b.h-a.h)*t)
}
impl CenterNav {
    pub fn gallery_visible(&self)->bool{self.gallery || !self.gallery_reveal.is_settled()}
    /// 仅在开合端点调整宿主表面。中间帧在表面内固定靠状态栏的一边。
    pub fn gallery_frame(&self,total:f32,bottom:bool)->GalleryFrame {
        if !self.gallery_visible(){return GalleryFrame{origin:0.,main:total,extent:total}}
        let t=self.gallery_reveal.value.clamp(0.,1.);
        let expanded_main=Gallery::main_height(total);
        let rest=if self.collapsed_height>0.{self.collapsed_height.min(total)}else{expanded_main};
        let extent=rest+(total-rest)*t;
        let main=rest+(expanded_main-rest)*t;
        GalleryFrame{origin:if bottom{total-extent}else{0.},main,extent}
    }
    pub fn toggle_gallery(&mut self){
        self.gallery=!self.gallery;
        self.focus=None;
        let end=if self.gallery{1.}else{0.};
        if crate::motion::effective_motion_level()==0{self.gallery_reveal.snap(end)}else{self.gallery_reveal.set_target(end)}
    }
    pub fn grid_down(&mut self,layout:ControlLayout,x:f32,y:f32)->bool{
        let Some(b)=layout.board else{return false};
        if !layout.viewport().contains(x,y){return false}
        let Some(i)=(0..super::grid::MAX).find(|i|b.cells[*i].w>0 && layout.tile(*i).contains(x,y))else{return false};
        let r=layout.tile(i);
        let resize=self.adjust==Some(i)&&x>=r.right()-18.&&y>=r.bottom()-18.;
        if self.adjust!=Some(i){self.adjust=None}
        self.incoming.clear();
        self.held_origin=r;
        self.grip.select(self.adjust);
        if resize{self.grip.press();}
        self.drag_delta=(0.,0.);
        self.gesture=Some((i,x,y,resize,b));
        true
    }
    pub fn grid_move(&mut self,x:f32,y:f32){
        if let Some((i,sx,sy,resize,b))=self.gesture{
            self.drag_delta=(x-sx,y-sy);
            if resize {
                let c=b.cells[i];
                let w=c.w as i32+crate::grid_resize::steps(x-sx,b.pitch);
                let h=c.h as i32+crate::grid_resize::steps(y-sy,b.row_pitch());
                let current=self.board.unwrap_or(b);
                let prev=current.cells[i];
                let valid=(1..=(b.cols-c.x) as i32).contains(&w)&&(1..=4).contains(&h);
                let mut accepted=false;
                if valid {
                    let next=b.changed(i,x-sx,y-sy,true);
                    let t=next.cells[i];
                    accepted=t.w as i32==w && t.h as i32==h && t.x==c.x && t.y==c.y &&
                        next.cells.iter().enumerate().all(|(j,d)| j==i||d.w==0||
                           d.x+d.w<=t.x||t.x+t.w<=d.x||d.y+d.h<=t.y||t.y+t.h<=d.y);
                    if accepted && (prev.w!=t.w||prev.h!=t.h) {
                        self.grip.transition(current.rect(i),next.rect(i));
                        self.board=Some(next);
                    }
                }
                let dest=self.board.unwrap_or(b).cells[i];
                self.grip.drag(x-sx-(dest.w as f32-c.w as f32)*b.pitch,y-sy-(dest.h as f32-c.h as f32)*b.row_pitch(),accepted);
            } else { self.board=Some(b.changed(i,x-sx,y-sy,false)); }
        }
    }
    pub fn lifted(&self)->Option<(usize,RectF)>{
        let (i,_,_,resize,b)=self.gesture?;
        let (dx,dy)=self.drag_delta;
        if resize || dx.hypot(dy)<5. {return None}
        Some((i,b.rect(i).translate(dx,dy)))
    }
    pub fn show_level(&mut self,index:Option<usize>){
        let target=if index.is_some(){1.}else{0.};
        if crate::motion::effective_motion_level()==0{
            self.detail=index;
            self.detail_phase.snap(target);
        }else{
            self.detail=index.or(self.detail);
            self.detail_phase.set_target(target);
        }
        self.focus=None;
    }
    pub fn reveal_added(&mut self,l:ControlLayout){
        let Some(i)=self.incoming.last().map(|v|v.0) else{return};
        let r=l.tile(i);
        let view=l.viewport();
        let delta=if r.y<view.y || r.h>view.h{r.y-view.y}else{(r.bottom()-view.bottom()).max(0.)};
        self.position.set_target((l.scroll+delta).clamp(0.,l.max_scroll));
    }
    pub fn add_from_gallery(&mut self, layout:EditLayout, pool:usize, i:usize, height:f32, delta:(f32,f32)){
        let Some(g)=layout.gallery else{return};
        self.adjust=None;
        self.focus=None;
        self.incoming.retain(|entry|entry.0!=i);
        if crate::motion::effective_motion_level()==0{return}
        let mut phase=SpringValue::smooth(0.);
        phase.set_target(1.);
        self.incoming.push((i,g.cell(pool).translate(delta.0,delta.1),height,phase));
    }
    pub(super) fn floating(&self,i:usize)->bool{
        self.held_card().is_some_and(|v|v.0==i)||self.incoming.iter().any(|v|v.0==i)
    }
    pub(super) fn overlay_cards(&self,l:ControlLayout,total:f32)->impl Iterator<Item=(usize,RectF)> + '_{
        self.incoming.iter().map(move |(i,source,old,phase)|{
            let from=source.translate(0.,if l.bottom{total-*old}else{0.});
            (*i,transition_rect(from,l.tile(*i),phase.value))
        }).chain(self.held_card())
    }
    pub fn held_card(&self)->Option<(usize,RectF)>{
        let (i,_)=self.lifted()?;
        Some((i,self.held_origin.translate(self.drag_delta.0,self.drag_delta.1)))
    }
    pub fn drop_to_pool(&self, width:f32, height:f32, x:f32, y:f32)->bool{
        self.gallery && self.lifted().is_some() && x>=0. && x<width
            && y>=self.gallery_frame(height,false).main && y<self.gallery_frame(height,false).extent
    }
    /// 手中磁贴按像素跟随，邻格按吸附目标让位。松手从最后一帧继续。
    pub fn animate_grid(&mut self, motion:&mut crate::LumaReorderBoard, ids:&[String], devices:&[String]) {
        let lifted=self.lifted();
        let Some(b)=self.board.as_mut() else{return};
        b.animate(motion,ids,devices);
        let Some((i,_,_,resize,origin))=self.gesture else{return};
        let Some(id)=(if i<BASE{ids.get(i)}else{devices.get(i-BASE)})else{return};
        let Some(tile)=motion.active_items.iter_mut().find(|t|t.id==*id)else{return};
        if resize {
            let mut target=*b;
            target.frames.fill(None);
            let r=self.grip.rect(target.rect(i));
            b.frames[i]=Some(r);
            // 松手时从同一帧续接重排，避免跳到另一条尺寸曲线。
            tile.width_spring.snap(r.w);
            tile.height_spring.snap(r.h);
            tile.width_spring.set_target(target.rect(i).w);
            tile.height_spring.set_target(target.rect(i).h);
            return;
        }
        let Some((_,r))=lifted else{return};
        tile.snap_to(r.x,r.y);
        tile.width_spring.snap(r.w);
        tile.height_spring.snap(r.h);
        b.frames[i]=Some(origin.rect(i));
    }
    pub fn grid_cancel(&mut self){
        if let Some((_,_,_,_,before))=self.gesture.take(){self.board=Some(before)}
    }
    pub fn offset(&self, max: f32) -> f32 {
        if max <= 0.0 {
            return 0.0;
        }
        self.position.value.clamp(0.0, max) + self.rubber.value
    }
    pub fn reveal(&mut self, p: &CenterPage) {
        if let Some(&t) = p.targets.iter().find(|t| Some(t.0) == self.focus) {
            self.select(p, t);
        } else {
            self.focus = None;
            self.jump(p.offset.clamp(0.0, p.max));
        }
    }
    pub fn step(&mut self, dt: f32) -> bool {
        self.grip.select(self.adjust);
        if !matches!(self.gesture,Some((_,_,_,true,_))) {self.grip.release();}
        let flying=self.grip.tick(dt) | !self.incoming.is_empty();
        self.incoming.retain_mut(|(_,_,_,s)|{
            s.step(dt);
            !s.is_settled() && crate::motion::effective_motion_level()!=0
        });
        let level=self.detail.is_some();
        let changing=level && self.detail_phase.step(dt);
        let closed=level && self.detail_phase.target==0. && self.detail_phase.is_settled();
        if closed{self.detail=None;}
        flying | changing | closed | self.position.step(dt) | self.rubber.step(dt) | self.bar.tick(dt) | self.gallery_scroll.step(dt) | self.gallery_reveal.step(dt)
    }
    pub fn wheel(&mut self, p: &CenterPage, delta: f32) -> bool {
        if p.max <= 0.0 {
            return false;
        }
        self.focus = None;
        let raw = self.position.target.clamp(0.0, p.max) - delta * 56.0;
        let next = raw.clamp(0.0, p.max);
        if crate::motion::effective_motion_level() == 0 {
            self.jump(next);
        } else {
            self.position.set_target(next);
            self.rubber.value = (self.rubber.value + (raw - next) * 0.24).clamp(-24.0, 24.0);
            self.rubber.set_target(0.0);
        }
        true
    }
    fn jump(&mut self, offset: f32) {
        self.position.snap(offset);
        self.rubber.snap(0.0);
    }
    pub fn pointer(&mut self, page: &CenterPage, x: f32, y: f32, press: bool) -> bool {
        if press {
            self.focus = None;
            self.jump(page.offset.clamp(0.0, page.max));
        }
        let m = page.metrics();
        let offset = if press {
            self.bar.press(m, x, y)
        } else {
            self.bar.move_to(m, x, y)
        };
        if let Some(offset) = offset {
            self.focus = None;
            self.jump(offset);
        }
        self.bar.dragging()
    }
    fn select(&mut self, p: &CenterPage, t: Target) {
        let (a, r, _) = t;
        self.focus = Some(a);
        if let Some(g)=p.gallery && matches!(a,A::EditCcPoolItem(_)){
            let dy=(r.y-g.view.y).min(0.)+(r.bottom()-g.view.bottom()).max(0.);
            self.gallery_scroll.snap((g.offset+dy).clamp(0.,g.max));
            return;
        }
        if !in_body(a) {
            return;
        }
        let margin = if matches!(a, A::VolumeSlider(_) | A::MonitorBrightnessSlider(_, _)) {
            21.0
        } else {
            4.0
        };
        let delta = if r.y < p.view.y + margin {
            r.y - p.view.y - margin
        } else {
            (r.bottom() + 4.0 - p.view.bottom()).max(0.0)
        };
        self.jump((p.offset + delta).clamp(0.0, p.max));
    }
    pub fn key(
        &mut self,
        p: &CenterPage,
        vk: usize,
        shift: bool,
        ctrl: bool,
        repeat: bool,
    ) -> KeyAction {
        use KeyAction::*;
        let items = &p.targets;
        if items.is_empty() {
            return Handled;
        }
        let current = items.iter().position(|t| Some(t.0) == self.focus);
        if let Some(i) = current {
            let a = items[i].0;
            if matches!(a, A::VolumeSlider(_) | A::MonitorBrightnessSlider(_, _)) {
                return match vk {
                    0x25 | 0x28 => Adjust(a, -1.0),
                    0x27 | 0x26 => Adjust(a, 1.0),
                    0x0D | 0x20 => Handled,
                    _ => self.navigate(p, vk, shift, current),
                };
            }
            if ctrl
                && matches!(vk, 0x25 | 0x27)
                && let A::EditCcGridItem(src) = a
            {
                let dst = if vk == 0x25 {
                    src.saturating_sub(1)
                } else {
                    src + 1
                };
                if dst != src
                    && let Some(t) = items.iter().find(|t| t.0 == A::EditCcGridItem(dst))
                {
                    self.select(p, *t);
                    return Reorder(src, dst);
                }
                return Handled;
            }
            if matches!(vk, 0x0D | 0x20) && !repeat {
                return Activate(a);
            }
        }
        self.navigate(p, vk, shift, current)
    }
    fn navigate(
        &mut self,
        p: &CenterPage,
        vk: usize,
        shift: bool,
        current: Option<usize>,
    ) -> KeyAction {
        let n = p.targets.len();
        let i = match vk {
            0x21 | 0x22 => {
                self.focus = None;
                self.jump(
                    (p.offset + if vk == 0x21 { -p.view.h } else { p.view.h }).clamp(0.0, p.max),
                );
                return KeyAction::Handled;
            }
            0x24 => {
                self.jump(0.0);
                0
            }
            0x23 => {
                self.jump(p.max);
                n - 1
            }
            0x09 | 0x25..=0x28 => {
                if (shift && vk == 9) || matches!(vk, 0x25 | 0x26) {
                    (current.unwrap_or(0) + n - 1) % n
                } else {
                    current.map_or(0, |i| (i + 1) % n)
                }
            }
            _ => return KeyAction::Handled,
        };
        self.select(p, p.targets[i]);
        KeyAction::Handled
    }
}

impl ControlLayout {
    pub fn page(self, split: &[usize]) -> CenterPage {
        let mut targets = self.all_controls();
        for &i in split {
            if let Some(k) = targets.iter().position(|t| t.0 == A::CcGridTile(i)) {
                let r = &mut targets[k].1;
                let arrow = super::detail_target(*r);
                if arrow.h == r.h { r.w = (r.w - arrow.w).max(1.0); }
                targets.insert(k + 1, (A::CcTileArrow(i), arrow, 9.0));
            }
        }
        CenterPage {
            view: self.viewport(),
            max: self.max_scroll,
            offset: self.scroll,
            gallery: None,
            targets,
        }
    }
}

#[derive(Clone,Copy,Debug,PartialEq)]
pub struct GalleryFrame {
    pub origin:f32,
    pub main:f32,
    pub extent:f32,
}
#[derive(Clone,Copy,Debug)]
pub struct Gallery {
 pub frames:[Option<RectF>;40],
 pub view:RectF,
 pub offset:f32,
 pub max:f32,
 pub cols:usize,
}
impl Gallery{
 pub fn main_height(total:f32)->f32{(total/1.5).max(136.).min(total)}
 pub fn new(w:f32,total:f32,count:usize,scroll:f32)->Self{
   Self::at(w,total,count,scroll,Self::main_height(total))
 }
 pub fn at(w:f32,total:f32,count:usize,scroll:f32,y:f32)->Self{
   let view=RectF::new(8.,y+34.,w-16.,(total-y-42.).max(0.));
   let cols=ControlLayout::quick_columns(w);
   let max=(count.div_ceil(cols) as f32*62.-view.h).max(0.);
   Self{frames:[None;40],view,cols,max,offset:scroll.clamp(0.,max)}
 }
 pub fn animate(&mut self,board:&mut crate::LumaReorderBoard,items:&[(String,String,String)]){
    let mut old=std::mem::take(&mut board.pool_items);
    let entering=old.is_empty();
    for (i,(id,glyph,label)) in items.iter().enumerate().take(self.frames.len()){
        let r=self.cell(i).translate(0.,self.offset);
        let mut tile=old.iter().position(|t|t.id==*id).map(|j|old.swap_remove(j))
            .unwrap_or_else(||crate::LumaTileItem::new(id,label,glyph,crate::Rgba::from_u8(0,0,0,0)));
        if !entering && !tile.initialized {tile.fly_rect(r.inset(5.,5.).translate(0.,-10.));}
        self.frames[i]=Some(tile.fly_rect(r));
        board.pool_items.push(tile);
    }
 }
 pub fn cell(&self,i:usize)->RectF{
    if let Some(Some(r))=self.frames.get(i){return r.translate(0.,-self.offset)}
    let pitch=(self.view.w-6.)/self.cols as f32;
    RectF::new(self.view.x+4.+pitch*(i%self.cols) as f32,self.view.y+3.+62.*(i/self.cols) as f32-self.offset,pitch-8.,54.)
 }
}
#[derive(Clone, Copy)]
pub struct EditLayout {
    pub live: Option<ControlLayout>,
    pub gallery:Option<Gallery>,
    pub unlocked: bool,
    pub view: RectF,
    pub max: f32,
    pub offset: f32,
    pub cols: usize,
    pub grid: usize,
    pub pool: usize,
    pub buttons: [RectF; 3],
    pub close: RectF,
}

impl EditLayout {
    pub fn new(w: f32, h: f32, grid: usize, pool: usize, offset: f32) -> Self {
        let cols = (((w - 20.0) / 84.0) as usize).clamp(2, 6);
        let grid = grid.min(BASE);
        let view = RectF::new(0.0, 68.0, w, (h - 116.0).max(0.0));
        let mut layout = Self {
            live: None,
            gallery:None,
            unlocked: false,
            view,
            grid,
            pool,
            cols,
            max: 0.0,
            offset: 0.0,
            close: RectF::new(w - 84.0, h - 44.0, 70.0, 32.0),
            buttons: Default::default(),
        };
        let end = layout.pool_top() + pool.div_ceil(cols) as f32 * 80.0;
        layout.max = (end - view.bottom()).max(0.0);
        if layout.max > 0.0 {
            layout.offset = offset.clamp(-24.0, layout.max + 24.0);
        }
        layout.buttons = [
            RectF::new(14.0, h - 44.0, (w - 110.0).clamp(60.0, 122.0), 32.0),
            RectF::new(w - 84.0, 12.0, 70.0, 32.0),
            layout.close,
        ];
        layout
    }
    pub fn inplace(layout: ControlLayout, unlocked: bool) -> Self {
        let mut edit = Self::new(layout.width, layout.height, layout.tiles, 0, 0.0);
        edit.live = Some(layout);
        if let Some(b)=layout.board{edit.cols=b.cols as usize;}
        edit.unlocked = unlocked || layout.board.is_some();
        edit.view = layout.viewport();
        edit.offset = layout.scroll;
        edit.max = layout.max_scroll;
        let w = layout.width;
        let y = layout.header();
        if w<322.{
            let unit=if layout.board.is_some(){(w-21.)/4.}else{(w-24.)/5.};
            edit.close=RectF::new(6.,y,unit,30.);
            edit.buttons=[RectF::new(9.+unit,y,unit,30.),RectF::new(w-6.-unit,y,unit,30.),edit.close];
            return edit
        }
        edit.close = RectF::new(12.0, y, 48.0, 30.0);
        edit.buttons = [
            RectF::new(64.0, y, 44.0, 30.0),
            RectF::new(w - 68.0, y, 54.0, 30.0),
            edit.close,
        ];
        edit
    }
    pub fn with_gallery(mut self,total:f32,pool:usize,nav:&CenterNav)->Self{
        if nav.gallery_visible() && let Some(l)=self.live{
            self.pool=pool;
            let frame=nav.gallery_frame(total,l.bottom);
            let mut gallery=Gallery::at(l.width,total,pool,nav.gallery_scroll.value,l.height);
            gallery.view.h=gallery.view.h.min((frame.extent-gallery.view.y).max(0.));
            gallery.frames=nav.gallery_frames;
            self.gallery=Some(gallery);
        }
        self
    }
    pub fn locks(self) -> Vec<Target> {
        let Some(l) = self.live else { return vec![] };
        let mut v = vec![(
            A::EditUnlock,
            RectF::new(112.0, l.header(), (l.width - 268.0).clamp(24.0, 68.0), 30.0),
            10.0,
        )];
        if l.board.is_some(){
            v.clear();
            v.push((A::EditSwapSliders,RectF::new(112.,l.header(),(l.width-188.).clamp(48.,104.),30.),10.));
        }
        if l.width<322.{
            let unit=if l.board.is_some(){(l.width-21.)/4.}else{(l.width-24.)/5.};
            for (i,t) in v.iter_mut().enumerate(){t.1=RectF::new(6.+(i+2)as f32*(unit+3.),l.header(),unit,30.)}
        }
        if self.unlocked {
            if l.board.is_none(){
            let r = l.slider_card();
            v.push((
                A::EditMoveSliders,
                RectF::new(r.x, r.y, r.w * 0.5, r.h),
                10.0,
            ));
            v.push((
                A::EditSwapSliders,
                RectF::new(r.x + r.w * 0.5, r.y, r.w * 0.5, r.h),
                10.0,
            ));
            }
            if let Some(y) = l.media_y {
                v.push((
                    A::EditMoveMedia,
                    RectF::new(8.0, y + 6.0, l.width - 16.0, 50.0),
                    10.0,
                ));
            }
        }
        v
    }
    pub fn pool_top(self) -> f32 {
        if self.live.is_some() {
            return f32::INFINITY;
        }
        72.0 - self.offset + self.grid.max(1).div_ceil(self.cols) as f32 * 86.0 + 40.0
    }
    pub fn cell(self, i: usize, pool: bool) -> RectF {
        if let Some(l) = self.live {
            if pool && let Some(g)=self.gallery{return g.cell(i)}
            return l.tile(i);
        }
        let col_w = ((self.view.w - 20.0) / self.cols as f32 - 8.0).max(1.0);
        let h = if pool { 72.0 } else { 78.0 };
        let top = if pool {
            self.pool_top()
        } else {
            72.0 - self.offset
        };
        RectF::new(
            14.0 + (i % self.cols) as f32 * (col_w + 8.0),
            top + (i / self.cols) as f32 * (h + 8.0),
            col_w,
            h,
        )
    }
    pub fn drop_cell(self,x:f32,y:f32,mut cell:super::grid::Cell)->Option<super::grid::Cell>{
        let layout=self.live?;
        let board=layout.board?;
        if !self.view.contains(x,y)||x<super::CONTROL_CENTER_PAD_DIP||x>layout.width-super::CONTROL_CENTER_PAD_DIP{return None}
        let line=(y-layout.shift()-54.)/board.row_pitch();
        if !(0.0..board.rows as f32+0.5).contains(&line){return None}
        cell.w=cell.w.clamp(1,board.cols);
        cell.h=cell.h.clamp(1,4);
        cell.x=(((x-super::CONTROL_CENTER_PAD_DIP)/board.pitch)as u8).min(board.cols-cell.w);
        cell.y=(line as u8).min(112);
        Some(cell)
    }
    pub fn slot(self, x: f32, y: f32) -> Option<usize> {
        if let Some(l) = self.live {
            return (0..self.grid).find(|i| self.view.contains(x, y) && l.tile(*i).contains(x, y));
        }
        if !self.view.contains(x, y)
            || x < 14.0
            || x > self.view.w - 14.0
            || y > self.pool_top() - 40.0
        {
            return None;
        }
        let col = (((x - 14.0) / (self.cell(0, false).w + 8.0)) as usize).min(self.cols - 1);
        let row = ((y - 72.0 + self.offset) / 86.0) as usize;
        Some((row * self.cols + col).min(self.grid))
    }
    pub fn page(self) -> CenterPage {
        let mut targets = Vec::new();
        for i in 0..self.grid {
            targets.push((A::EditCcGridItem(i), self.cell(i, false), 11.0));
        }
        if self.grid < BASE || self.gallery.is_some() {
            for i in 0..self.pool {
                targets.push((A::EditCcPoolItem(i), self.cell(i, true), 10.0));
            }
        }
        targets.extend(self.locks());
        let first = if self.live.is_some() {
            A::EditGallery
        } else {
            A::EditOpenBarSettings
        };
        for (a, r) in [first, A::EditApply, A::EditCancel]
            .into_iter()
            .zip(self.buttons)
        {
            targets.push((a, r, 10.0));
        }
        CenterPage {
            view: self.view,
            max: self.max,
            offset: self.offset,
            gallery:self.gallery,
            targets,
        }
    }
    pub fn hit(self, x: f32, y: f32) -> Option<Target> {
        if self.close.contains(x, y) {
            return Some((A::EditCancel, self.close, 8.0));
        }
        self.page()
            .visible()
            .into_iter()
            .find(|t| t.1.contains(x, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gallery_flight_and_full_catalog_keep_device_slots_separate(){
        use super::super::grid::{Board, recommendations};
        assert_eq!(recommendations("volume")[0],(1,4));
        assert_eq!(recommendations("brightness:merged")[0],(1,4));
        assert_eq!(recommendations("wifi")[0],(1,2));
        let ids=(0..BASE).map(|i|i.to_string()).collect::<Vec<_>>();
        let b=Board::resolve(372.,&ids,&["volume".into()],&Default::default(),[1;BASE],0,false);
        assert!(BASE>12 && b.cells[..=BASE].iter().all(|c|c.w>0));
        for bottom in [false,true]{
            let mut nav=CenterNav::default();
            nav.board=Some(b);
            nav.toggle_gallery();
            nav.gallery_reveal.snap(1.);
            let l=ControlLayout::new(372.,284.,BASE,0,false,bottom).with_nav(&nav);
            let edit=EditLayout::inplace(l,true).with_gallery(426.,1,&nav);
            let src=edit.gallery.unwrap().cell(0);
            nav.add_from_gallery(edit,0,BASE-1,426.,(0.,0.));
            if crate::motion::effective_motion_level()==0{continue}
            assert_eq!(nav.overlay_cards(l,426.).next().unwrap().1.y,src.y);
            nav.reveal_added(l);
            nav.step(0.016);
            let mid=nav.overlay_cards(l,426.).next().unwrap().1;
            assert_ne!(mid.y,src.y);
            for _ in 0..180 {nav.step(0.016);}
            assert!(nav.overlay_cards(l,426.).next().is_none());
            let dst=ControlLayout::new(372.,284.,BASE,0,false,bottom).with_nav(&nav);
            assert!(dst.tile(BASE-1).bottom()<=dst.viewport().bottom()+1.);
        }
    }
    #[test]
    fn gallery_drop_uses_empty_cell_without_reordering_neighbors(){
        use super::super::grid::{Board,Cell};
        let mut nav=CenterNav::default();
        let b=Board::resolve(372.,&["a".into()],&[],&Default::default(),[1; BASE],0,false);
        nav.board=Some(b);
        let l=ControlLayout::new(372.,240.,1,0,false,false).with_nav(&nav);
        let edit=EditLayout::inplace(l,false);
        let dest=edit.drop_cell(315.,l.tile(0).y+15.,Cell::default()).unwrap();
        assert_eq!((dest.x,dest.y),(3,0));
        assert_eq!(b.place(1,dest).cells[0],b.cells[0]);
        assert!(edit.drop_cell(315.,300.,dest).is_none());
    }
    #[test]
    fn levels_move_without_unlock_and_resize_only_on_handle(){
        let mut nav=CenterNav::default();
        let b=super::super::grid::Board::resolve(372.,&[],&["volume".into()],&Default::default(),nav.sizes,0,false);
        nav.board=Some(b);
        let l=ControlLayout::new(372.,420.,0,0,false,false).with_nav(&nav);
        let r=l.tile(BASE);
        nav.grid_down(l,r.x+12.,r.y+10.);
        assert!(nav.gesture.is_some());
        assert!(!EditLayout::inplace(l,false).locks().iter().any(|v|v.0==A::EditUnlock));
        nav.gallery=true;
        nav.gallery_reveal.snap(1.);
        nav.grid_move(40.,460.);
        let (_,held)=nav.lifted().unwrap();
        assert_eq!((held.w,held.h),(r.w,r.h));
        assert!(nav.drop_to_pool(372.,630.,40.,460.));
        assert!(!nav.drop_to_pool(372.,630.,40.,410.));
        nav.grid_cancel();
        nav.adjust=Some(BASE);
        assert!(nav.grid_down(l,r.right()-5.,r.bottom()-5.));
        nav.grid_move(r.right()-5.-2.*b.pitch,r.bottom()-5.);
        assert_eq!(nav.board.unwrap().cells[BASE].w,2);
        assert!(!nav.drop_to_pool(372.,630.,40.,460.));
        nav.grid_cancel();
        assert_eq!(nav.board.unwrap().cells,b.cells);
        for _ in 0..60 {nav.step(0.016);}
        nav.adjust=None;
        nav.grip.select(None);
        assert!(nav.grip.paint(BASE).is_some());
        assert!(nav.grid_down(l,r.right()-5.,r.bottom()-5.));
        assert!(matches!(nav.gesture,Some((_,_,_,false,_))));
        nav.grid_cancel();
        for _ in 0..60 {nav.step(0.016);}
        assert!(nav.grip.paint(BASE).is_none());
    }
    #[test]
    fn compact_level_opens_without_setting_and_respects_vertical_drag(){
        for bottom in [false,true]{
            let mut nav=CenterNav::default();
            let mut saved=super::super::grid::Saved::new();
            saved.insert("display".into(),[0,0,1,1,0]);
            saved.insert("volume".into(),[1,0,1,3,1]);
            nav.board=Some(super::super::grid::Board::resolve(372.,&[],&["display".into(),"volume".into()],&saved,nav.sizes,0,false));
            let base=ControlLayout::new(372.,440.,0,1,false,bottom);
            let l=base.with_nav(&nav);
            let r=l.tile(BASE);
            assert_eq!(l.hit(r.x+12.,r.y+18.).unwrap().0,A::LevelPage(Some(0)));
            let v=l.tile(BASE+1);
            assert!((l.level_ratio(1,v.x+1.,v.y+v.h*0.25)-0.75).abs()<0.001);
            nav.detail=Some(0);
            let detail=base.with_nav(&nav);
            let slider=detail.slider(0);
            assert!(matches!(detail.hit(slider.x+10.,slider.y+10.).unwrap().0,A::MonitorBrightnessSlider(0,_)));
            assert!(detail.controls().iter().all(|(a,_,_)|matches!(a,A::LevelPage(None)|A::MonitorBrightnessSlider(0,_))));
        }
    }
    #[test]
    fn gallery_anchor_survives_clamp_and_reversal(){
        for bottom in [false,true]{
            for (rest,total) in [(420.,630.),(580.,630.),(630.,630.)]{
                let mut nav=CenterNav::default();
                nav.collapsed_height=rest;
                nav.gallery=true;
                for t in [0.,0.25,0.65,0.33,0.75,1.]{
                    nav.gallery_reveal.snap(t);
                    let f=nav.gallery_frame(total,bottom);
                    assert!((f.origin+if bottom{f.extent}else{0.}-if bottom{total}else{0.}).abs()<0.01);
                    assert!((f.extent-f.main-210.*t).abs()<0.01);
                    assert!((f.extent-(rest+(total-rest)*t)).abs()<0.01);
                    let y=132.+f.origin;
                    assert_eq!(y-f.origin,132.);
                }
                nav.gallery_reveal.snap(0.4);
                nav.gallery_reveal.set_target(1.);
                let mid=nav.gallery_frame(total,bottom);
                nav.gallery=false;
                nav.gallery_reveal.set_target(0.);
                assert_eq!(nav.gallery_frame(total,bottom),mid);
            }
        }
    }
    #[test]
    fn gallery_preserves_live_geometry_and_scroll(){
        for bottom in [false,true]{
            let mut nav=CenterNav::default();
            nav.sizes[0]=2;
            let live=ControlLayout::new(372.,420.,8,2,false,bottom).with_nav(&nav);
            nav.gallery=true;
            nav.gallery_reveal.snap(1.);
            let mut e=EditLayout::inplace(live,false).with_gallery(630.,19,&nav);
            assert_eq!(Gallery::main_height(630.),420.);
            assert_eq!(e.cell(0,false).w,live.tile(0).w);
            assert!(e.cell(0,false).w>150.);
            let first=e.cell(0,true);
            assert!(first.y>=420.);
            assert_eq!(e.hit(first.x+5.,first.y+5.).unwrap().0,A::EditCcPoolItem(0));
            nav.focus=Some(A::EditCcPoolItem(18));
            nav.reveal(&e.page());
            assert_eq!(nav.offset(live.max_scroll),0.);
            e=e.with_gallery(630.,19,&nav);
            assert!(e.page().focus_rect(nav.focus).is_some());
            assert_eq!(e.cell(0,false).y,live.tile(0).y);
        }
    }
    #[test]
    fn keyboard_never_changes_devices_outside_focused_slider() {
        let mut nav = CenterNav::default();
        let page = ControlLayout::new(372.0, 540.0, 4, 2, true, false).page(&[0, 1]);
        assert_eq!(
            nav.key(&page, 0x27, false, false, false),
            KeyAction::Handled
        );
        assert_eq!(nav.focus, Some(A::OpenSearch));
        for _ in 0..3 {
            nav.key(&page, 9, false, false, false);
        }
        assert_eq!(
            nav.key(&page, 0x0D, false, false, false),
            KeyAction::Activate(A::CcTileArrow(0))
        );
        assert_eq!(nav.key(&page, 0x0D, false, false, true), KeyAction::Handled);
        nav.focus = Some(A::MonitorBrightnessSlider(1, 0.0));
        assert_eq!(
            nav.key(&page, 0x26, false, false, false),
            KeyAction::Adjust(A::MonitorBrightnessSlider(1, 0.0), 1.0)
        );
        nav.key(&page, 9, true, false, false);
        assert_eq!(nav.focus, Some(A::MonitorBrightnessSlider(0, 0.0)));
    }

    #[test]
    fn compact_keyboard_reveals_all_controls_and_keeps_header_fixed() {
        for bottom in [false, true] {
            for (w, h) in [(204.0, 170.0), (240.0, 276.0), (372.0, 284.0)] {
                let mut nav = CenterNav::default();
                let layout = ControlLayout::new(w, h, 12, 3, true, bottom);
                let initial = layout.page(&[0, 1]);
                for &(a, _, _) in &initial.targets {
                    let page = layout.with_nav(&nav).page(&[0, 1]);
                    nav.key(&page, 9, false, false, false);
                    let after = layout.with_nav(&nav);
                    assert_eq!(nav.focus, Some(a));
                    let (r, _) = after.page(&[0, 1]).focus_rect(nav.focus).unwrap();
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h);
                    assert_eq!(after.header(), layout.header());
                    if in_body(a) {
                        assert!(
                            r.y >= after.viewport().y && r.bottom() <= after.viewport().bottom()
                        );
                    }
                }
                assert!(nav.offset(layout.max_scroll) > 0.0);
                nav.key(&layout.with_nav(&nav).page(&[]), 0x24, false, false, false);
                assert_eq!(nav.offset(layout.max_scroll), 0.0);
            }
        }
    }

    #[test]
    fn unavailable_devices_skip_pointer_and_keyboard() {
        let mut nav = CenterNav::default();
        nav.audio_unavailable = true;
        nav.media_disabled = [true, false, true];
        let layout = ControlLayout::new(372.0, 540.0, 4, 0, true, false).with_nav(&nav);
        let slider = layout.slider(0);
        assert!(layout.hit(slider.x + 10.0, slider.y + 10.0).is_none());
        for i in [0, 2] {
            let r = layout.media_button(i);
            assert!(layout.hit(r.x + 8.0, r.y + 8.0).is_none());
        }
        let page = layout.page(&[]);
        for a in [
            A::ToggleVolumeMute,
            A::VolumeSlider(0.0),
            A::MediaNext,
            A::MediaPrev,
        ] {
            assert!(page.focus_rect(Some(a)).is_none());
        }
        assert!(page.focus_rect(Some(A::OpenVolumeMixer)).is_some());
        assert!(page.focus_rect(Some(A::MediaPlayPause)).is_some());
    }

    #[test]
    fn edit_live_layout_matches_display_for_all_module_orders() {
        for width in [240., 320., 372.] {
            for bottom in [false, true] {
                for modules in 0..12 {
                    let mut nav = CenterNav::default();
                    nav.modules = modules;
                    nav.sizes[..12].copy_from_slice(&[2, 2, 3, 1, 1, 2, 1, 1, 1, 1, 3, 2]);
                    let h = ControlLayout::sized_height(width, 12, 2, true, nav.sizes, modules);
                    let l = ControlLayout::new(width, h, 12, 2, true, bottom).with_nav(&nav);
                    let edit = EditLayout::inplace(l, false);
                    assert_eq!(l.max_scroll, 0.);
                    for i in 0..12 {
                        let r = l.tile(i);
                        let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
                        assert_eq!(edit.hit(x, y).unwrap().0, A::EditCcGridItem(i));
                        assert_eq!(edit.slot(x, y), Some(i));
                        assert!(r.bottom() <= l.footer_y());
                        assert!(r.right() <= width);
                        assert!(!l.slider_card().contains(x, y));
                        assert!(edit.hit(l.slider(0).x, l.slider(0).y).is_none());
                    }
                    let unlocked = EditLayout::inplace(l, true);
                    assert_eq!(
                        unlocked.hit(22., l.slider(0).y).unwrap().0,
                        A::EditMoveSliders
                    );
                    assert_eq!(
                        unlocked.hit(22., l.media_y.unwrap() + 20.).unwrap().0,
                        A::EditMoveMedia
                    );
                }
            }
        }
    }

    #[test]
    fn edit_pool_exposes_every_catalog_entry_after_unpinning() {
        for grid in 0..=3 {
            for width in [240.0, 372.0, 680.0] {
                let pool = 20 - grid;
                let layout = EditLayout::new(width, 260.0, grid, pool, 0.0);
                assert_eq!(layout.pool, pool);
                let end = EditLayout::new(width, 260.0, grid, pool, layout.max);
                let r = end.cell(pool - 1, true);
                assert!(r.y >= end.view.y && r.bottom() <= end.view.bottom());
                assert_eq!(
                    end.hit(r.x + 4.0, r.y + 4.0).unwrap().0,
                    A::EditCcPoolItem(pool - 1)
                );
                assert!(
                    end.page()
                        .focus_rect(Some(A::EditCcPoolItem(pool - 1)))
                        .is_some()
                );
            }
        }
    }

    #[test]
    fn edit_hit_scroll_drop_and_keyboard_share_geometry() {
        for w in [210.0, 332.0, 400.0, 680.0] {
            let mut nav = CenterNav::default();
            let layout = EditLayout::new(w, 228.0, 8, 10, 0.0);
            let page = layout.page();
            nav.key(&page, 9, false, false, false);
            assert_eq!(
                nav.key(&page, 0x27, false, true, false),
                KeyAction::Reorder(0, 1)
            );
            for i in 0..8 {
                nav.focus = Some(A::EditCcGridItem(i));
                nav.reveal(&page);
                let current = EditLayout::new(w, 228.0, 8, 10, nav.offset(page.max));
                let r = current.cell(i, false);
                assert_eq!(current.slot(r.x + 5.0, r.y + 5.0), Some(i));
                assert_eq!(
                    current.hit(r.x + 5.0, r.y + 5.0).unwrap().0,
                    A::EditCcGridItem(i)
                );
            }
            let end = EditLayout::new(w, 228.0, 8, 10, layout.max);
            let r = end.cell(9, true);
            assert_eq!(
                end.hit(r.x + 6.0, r.y + 6.0).unwrap().0,
                A::EditCcPoolItem(9)
            );
            for r in end.buttons {
                assert!(
                    r.x >= 0.0
                        && r.right() <= w
                        && (r.y > layout.view.bottom() || r.bottom() <= layout.view.y)
                );
            }
            assert!(end.slot(r.x + 6.0, r.y + 6.0).is_none());
        }
    }
}
