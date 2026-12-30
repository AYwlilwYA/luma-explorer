//! 整格调整。内容仅响应已验证的格数，把手单独跟随指针。
use crate::RectF;

pub fn steps(delta:f32,pitch:f32)->i32 {
    if !delta.is_finite() || pitch<=0. {return 0}
    (delta/pitch).round() as i32
}

#[derive(Clone,Copy,Debug,Default)]
struct Axis {v:f32, speed:f32,target:f32}
impl Axis {
    fn tick(&mut self,dt:f32)->bool{
        if self.v==self.target && self.speed==0. {return false}
        let mut t=dt.clamp(0.,0.08);
        while t>0. {
            let h=t.min(0.004);
            self.speed+=((self.target-self.v)*660.-self.speed*43.)*h;
            self.v+=self.speed*h;
            t-=h;
        }
        if (self.target-self.v).abs()<0.001 && self.speed.abs()<0.02 || crate::motion::effective_motion_level()==0 {
            self.v=self.target; self.speed=0.;
        }
        true
    }
}

#[derive(Clone,Copy,Debug,Default)]
pub struct Grip {
    show:Axis,held:Axis,x:Axis,y:Axis,phase:Axis,from:Option<RectF>
}
impl Grip{
    pub fn set_visible(&mut self,on:bool){self.show.target=if on{1.}else{0.};if !on{self.release()}}
    pub fn press(&mut self){self.held.target=1.;}
    pub fn release(&mut self){self.held.target=0.;self.x.target=0.;self.y.target=0.;}
    pub fn drag(&mut self,dx:f32,dy:f32,valid:bool){
        let k=if valid{12.}else{4.};
        self.x.target=k*(dx/24.).tanh(); self.y.target=k*(dy/24.).tanh();
    }
    pub fn transition(&mut self,from:RectF,to:RectF){
        self.from=Some(from); self.phase=Axis{target:1.,..Default::default()};
        if from.x==to.x && from.y==to.y && from.w==to.w && from.h==to.h{self.from=None}
    }
    pub fn rect(&self,target:RectF)->RectF{
        let Some(r)=self.from else{return target};
        let k=self.phase.v;
        let lerp=|a:f32,b:f32|a+(b-a)*k;
        RectF::new(lerp(r.x,target.x),lerp(r.y,target.y),lerp(r.w,target.w),lerp(r.h,target.h))
    }
    pub fn active(&self)->bool {
        [self.show,self.held,self.x,self.y,self.phase].iter().any(|s|s.v!=s.target || s.speed!=0.)
    }
    pub fn tick(&mut self,dt:f32)->bool{
        let dirty=self.show.tick(dt)|self.held.tick(dt)|self.x.tick(dt)|self.y.tick(dt)|self.phase.tick(dt);
        if self.phase.v==1. {self.from=None;}
        dirty
    }
    #[cfg(windows)]
    pub fn draw(&self,c:&crate::LumaCanvas,r:RectF,p:&crate::LumaPalette,a:f32){
        self.draw_with_radius(c,r,p,a,8.);
    }
    #[cfg(windows)]
    pub fn draw_with_radius(&self,c:&crate::LumaCanvas,r:RectF,p:&crate::LumaPalette,a:f32,radius:f32){
        let k=self.show.v;
        if k<0.001{return}
        let radius=radius.min(r.w.min(r.h)*0.5);
        let size=(15f32.max(radius)+4.*self.held.v)*k;
        let stroke=(1.+3.*k+self.held.v).max(1.);
        let pad=stroke*0.5+0.5;
        let q=r.translate(self.x.v,self.y.v);
        c.stroke_rounded(r.inset(1.,1.),(radius-1.).max(0.),1.,p.accent.mul_alpha(a*k*0.7));
        c.push_clip(RectF::new(q.right()-size,q.bottom()-size,size+1.,size+1.));
        c.stroke_rounded(q.inset(pad,pad),(radius-pad).max(0.),stroke,p.text_primary.mul_alpha(a*k));
        c.pop_clip();
    }
}
/// 交互只看调用方的选中项。旧图形独立退场，快速重选时继承弹簧速度。
#[derive(Clone, Copy, Debug, Default)]
pub struct GripSlots {
    owner: Option<usize>,
    current: Grip,
    leaving: Option<(usize, Grip)>,
}

impl std::ops::Deref for GripSlots {
    type Target = Grip;
    fn deref(&self) -> &Grip { &self.current }
}
impl std::ops::DerefMut for GripSlots {
    fn deref_mut(&mut self) -> &mut Grip { &mut self.current }
}

impl GripSlots {
    pub fn select(&mut self, next: Option<usize>) {
        if self.owner == next { return; }
        let resume = self.leaving.filter(|(i,_)| Some(*i)==next);
        if resume.is_some() {self.leaving=None;}
        if let Some(index)=self.owner {
            self.current.set_visible(false);
            if self.current.show.v>0.001 {
                self.leaving=Some((index,self.current));
            }
        }
        self.current=resume.map(|(_,g)|g).unwrap_or_default();
        self.owner=next;
        self.current.set_visible(next.is_some());
    }
    pub fn tick(&mut self,dt:f32)->bool {
        let mut dirty=self.current.tick(dt);
        if let Some((_,g))=&mut self.leaving {
            dirty|=g.tick(dt);
            if !g.active(){self.leaving=None; dirty=true;}
        }
        dirty
    }
    pub fn paint(&self,index:usize)->Option<Grip> {
        if self.owner==Some(index){return Some(self.current);}
        self.leaving.filter(|(i,_)|*i==index).map(|(_,g)|g)
    }
    pub fn active(&self)->bool { self.current.active() || self.leaving.is_some() }
}

#[cfg(test)]
mod tests{
 use super::*;
     #[test]
    fn exit_is_paint_only_and_reverses_without_jumping() {
        let mut slots=GripSlots::default();
        slots.select(Some(4));
        for _ in 0..60{slots.tick(0.016);}
        slots.select(None);
        assert_eq!(slots.owner,None);
        assert!(slots.active());
        assert_eq!(slots.paint(4).unwrap().show.v,1.);
        if crate::motion::effective_motion_level()!=0 {
            slots.tick(0.02);
            let partial=slots.paint(4).unwrap().show.v;
            assert!(partial>0. && partial<1.);
            slots.select(Some(4));
            assert_eq!(slots.paint(4).unwrap().show.v,partial);
        }
        slots.select(Some(7));
        assert!(slots.paint(4).is_some() && slots.paint(7).is_some());
        for _ in 0..90{slots.tick(0.016);}
        assert!(slots.paint(4).is_none() && !slots.active());
        slots.select(None);
        for _ in 0..90{slots.tick(0.016);}
        assert!(slots.paint(7).is_none() && !slots.active());
    }
#[test]fn snap_and_settle(){
 assert_eq!(steps(49.,100.),0);assert_eq!(steps(-51.,100.),-1);
 let mut g=Grip::default();g.set_visible(true);g.press();g.drag(50.,0.,false);
 let a=RectF::new(0.,0.,40.,40.);let b=RectF::new(0.,0.,88.,40.);
 g.transition(a,b);assert_eq!(g.rect(b).w,40.);
 for _ in 0..60 {g.tick(0.016);}
 assert_eq!(g.rect(b).w,88.);assert!(g.x.v<=4.);
 g.release();for _ in 0..60{g.tick(0.016);}assert_eq!(g.x.v,0.);
 }
}
