use super::Frame;
use std::collections::BTreeMap;
use vello_common::{
    color::{AlphaColor, Srgb},
    kurbo::{Affine, BezPath, Rect, Stroke},
    paint::{Image, ImageId, ImageSource},
    peniko::{Fill, FontData},
};
use wenlan_model::{drawing as d, id::AssetId};

fn geometry(path: &d::Path) -> BezPath {
    let xy = |p: d::Point| (p.x, p.y);
    let mut result = BezPath::new();
    for element in &path.elements {
        match *element {
            d::PathElement::Move(p) => result.move_to(xy(p)),
            d::PathElement::Line(p) => result.line_to(xy(p)),
            d::PathElement::Quad { control, to } => result.quad_to(xy(control), xy(to)),
            d::PathElement::Cubic {
                control1,
                control2,
                to,
            } => result.curve_to(xy(control1), xy(control2), xy(to)),
            d::PathElement::Close => result.close_path(),
        }
    }
    result
}
pub(super) fn color(p: d::Paint, theme: &d::Theme) -> AlphaColor<Srgb> {
    let c = p.resolve(theme);
    AlphaColor::from_rgba8(c.r, c.g, c.b, c.a)
}
fn rule(r: d::FillRule) -> Fill {
    match r {
        d::FillRule::NonZero => Fill::NonZero,
        d::FillRule::EvenOdd => Fill::EvenOdd,
    }
}

// These renderer releases expose matching methods but have no shared canvas trait.
// Generate both entry points from one exhaustive match on the domain command.
macro_rules! replay {
    ($name:ident,$canvas:ty $(,$arg:ident:$ty:ty)? => $image:expr) => {
        pub(super) fn $name(frame:&Frame,ctx:&mut $canvas,scale:f64 $(,$arg:$ty)?) {
            let page=frame.list.page;
            let mut current=Affine::scale(scale)*Affine::translate((-page.x,-page.y));
            let mut clips=0usize;
            let mut stack=Vec::new();
            ctx.set_transform(current);
            for (index,item) in frame.list.items.iter().enumerate() {
                match &item.command{
                    d::DrawCommand::Save=>stack.push((current,clips)),
                    d::DrawCommand::Restore=>{
                        // Frame::new validated the full graphics stack.
                        let (saved,n)=stack.pop().expect("validated graphics stack");
                        for _ in n..clips{ctx.pop_clip_path();}
                        clips=n;
                        current=saved;
                        ctx.set_transform(current);
                    }
                    d::DrawCommand::Transform(t)=>{
                        current*=Affine::new([t.a,t.b,t.c,t.d,t.e,t.f]);
                        ctx.set_transform(current);
                    }
                    d::DrawCommand::Clip(path)=>{
                        ctx.set_fill_rule(rule(path.rule));
                        ctx.push_clip_path(&geometry(path));
                        clips+=1;
                    }
                    d::DrawCommand::Path(path)=>{
                        let geometry=geometry(&path.path);
                        if let Some(fill)=path.fill {
                            ctx.set_fill_rule(rule(path.path.rule));
                            ctx.set_paint(color(fill,&frame.theme));
                            ctx.fill_path(&geometry);
                        }
                        if let Some(stroke)=&path.stroke{
                            ctx.set_stroke(Stroke::new(stroke.width));
                            ctx.set_paint(color(stroke.paint,&frame.theme));
                            ctx.stroke_path(&geometry);
                        }
                    }
                    d::DrawCommand::Glyphs(run)=>{
                        ctx.set_paint(color(run.paint,&frame.theme));
                        ctx.set_fill_rule(Fill::NonZero);
                        let font=FontData::new(frame.assets.fonts[&run.font].clone(),run.face_index);
                        super::color_glyph::paint_run(ctx,run,&font,current,frame.color_runs.contains(&index));
                    }
                    d::DrawCommand::Image(img)=>{
                        let d=img.destination;
                        let pix=&frame.assets.images[&img.asset];
                        let source=($image)(img.asset,pix $(,$arg)?);
                        let place=Affine::translate((d.x,d.y))*Affine::scale_non_uniform(d.width/f64::from(pix.width()),d.height/f64::from(pix.height()));
                        ctx.set_transform(current*place);
                        ctx.set_paint(Image{image:source,sampler:Default::default()});
                        ctx.set_fill_rule(Fill::NonZero);
                        ctx.fill_rect(&Rect::new(0.0,0.0,f64::from(pix.width()),f64::from(pix.height())));
                        ctx.set_transform(current);
                    }
                }
            }
            for _ in 0..clips{ctx.pop_clip_path();}
        }
    };
}
use std::sync::Arc;
use vello_common::pixmap::Pixmap;
replay!(cpu, vello_cpu::RenderContext => |_, p: &Arc<Pixmap>| {
    ImageSource::Pixmap(p.clone())
});
replay!(hybrid,vello_hybrid::Scene,ids:&BTreeMap<AssetId,ImageId> => |id,_,ids:&BTreeMap<AssetId,ImageId>|ImageSource::OpaqueId(ids[&id]));
