//! Presentation structure with native object, master and animation target identities.
use crate::document::TextRun;
use crate::drawing::{Paint, Point, Rect};
use crate::id::{AssetId, EffectId, MasterId, SlideId, SlideObjectId};
use crate::{ModelError, Validate};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoShape {
    Rectangle,
    Ellipse,
    Diamond,
    Triangle,
    Arrow,
    RoundRectangle,
}
wire_enum!(AutoShape { Rectangle=0, Ellipse=1, Diamond=2, Triangle=3, Arrow=4, RoundRectangle=5 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextRole {
    Title,
    Body,
    TextBox,
}
wire_enum!(TextRole { Title=0, Body=1, TextBox=2 });

#[derive(Clone, Debug, PartialEq)]
pub enum ObjectKind {
    Text(TextRole),
    Shape(AutoShape),
    Picture(AssetId),
}
wire_variants!(ObjectKind { Text(TextRole)=0, Shape(AutoShape)=1, Picture(AssetId)=2 });

#[derive(Clone, Debug, PartialEq)]
pub struct SlideObject {
    pub id: SlideObjectId,
    pub kind: ObjectKind,
    /// Slide-local logical points. Objects may extend beyond the slide.
    pub bounds: Rect,
    pub rotation_degrees: f64,
    pub fill: Option<Paint>,
    pub paragraphs: Vec<Vec<TextRun>>,
}
wire_struct!(SlideObject {
    id,
    kind,
    bounds,
    rotation_degrees,
    fill,
    paragraphs
});

impl Validate for SlideObject {
    fn validate(&self) -> Result<(), ModelError> {
        self.bounds.validate()?;
        if self.bounds.width <= 0.0
            || self.bounds.height <= 0.0
            || !self.rotation_degrees.is_finite()
        {
            return Err(ModelError::new("invalid slide object geometry"));
        }
        if matches!(self.kind, ObjectKind::Picture(_)) && !self.paragraphs.is_empty() {
            return Err(ModelError::new("a picture cannot contain text paragraphs"));
        }
        for run in self.paragraphs.iter().flatten() {
            run.validate()?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Master {
    pub id: MasterId,
    pub name: String,
    pub background: Option<Paint>,
    /// Paint order runs from back to front.
    pub objects: Vec<SlideObject>,
}
wire_struct!(Master {
    id,
    name,
    background,
    objects
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionEffect {
    None,
    Cut,
    Fade,
}
wire_enum!(TransitionEffect { None=0, Cut=1, Fade=2 });

#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub effect: TransitionEffect,
    pub duration_ms: u32,
    pub advance_on_click: bool,
    pub advance_after_ms: Option<u32>,
}
wire_struct!(Transition {
    effect,
    duration_ms,
    advance_on_click,
    advance_after_ms
});

impl Default for Transition {
    fn default() -> Self {
        Self {
            effect: TransitionEffect::None,
            duration_ms: 0,
            advance_on_click: true,
            advance_after_ms: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Click,
    WithPrevious,
    AfterPrevious,
}
wire_enum!(Trigger { Click=0, WithPrevious=1, AfterPrevious=2 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectEffect {
    Appear,
    Fade,
    Wipe,
    FlyIn,
    Spin,
}
wire_enum!(ObjectEffect { Appear=0, Fade=1, Wipe=2, FlyIn=3, Spin=4 });

#[derive(Clone, Debug, PartialEq)]
pub struct Cubic {
    pub control1: Point,
    pub control2: Point,
    pub end: Point,
}
wire_struct!(Cubic {
    control1,
    control2,
    end
});

/// Relative slide coordinates, starting at the origin of the animated displacement.
#[derive(Clone, Debug, PartialEq)]
pub enum MotionSegment {
    Line(Point),
    Cubic(Cubic),
}
wire_variants!(MotionSegment { Line(Point)=0, Cubic(Cubic)=1 });

#[derive(Clone, Debug, PartialEq)]
pub enum Animation {
    Effect(ObjectEffect),
    Motion(Vec<MotionSegment>),
}
wire_variants!(Animation { Effect(ObjectEffect)=0, Motion(Vec<MotionSegment>)=1 });

#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    pub id: EffectId,
    pub target: SlideObjectId,
    /// Zero-based paragraph index. None targets the whole object.
    pub paragraph: Option<u32>,
    pub animation: Animation,
    pub trigger: Trigger,
    pub delay_ms: u32,
    pub duration_ms: u32,
}
wire_struct!(Effect {
    id,
    target,
    paragraph,
    animation,
    trigger,
    delay_ms,
    duration_ms
});

#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    pub id: SlideId,
    pub master: Option<MasterId>,
    /// None inherits the background from the master.
    pub background: Option<Paint>,
    pub objects: Vec<SlideObject>,
    pub notes: String,
    pub transition: Transition,
    /// Authored timeline in playback order.
    pub effects: Vec<Effect>,
}
wire_struct!(Slide {
    id,
    master,
    background,
    objects,
    notes,
    transition,
    effects
});

#[derive(Clone, Debug, PartialEq)]
pub struct Deck {
    pub width_pt: f64,
    pub height_pt: f64,
    pub masters: Vec<Master>,
    pub slides: Vec<Slide>,
}
wire_struct!(Deck {
    width_pt,
    height_pt,
    masters,
    slides
});
impl Default for Deck {
    fn default() -> Self {
        Self {
            width_pt: 960.0,
            height_pt: 540.0,
            masters: Vec::new(),
            slides: Vec::new(),
        }
    }
}

impl Deck {
    pub(crate) fn asset_links(&self) -> impl Iterator<Item = AssetId> + '_ {
        self.masters
            .iter()
            .flat_map(|m| &m.objects)
            .chain(self.slides.iter().flat_map(|s| &s.objects))
            .filter_map(|object| match object.kind {
                ObjectKind::Picture(asset) => Some(asset),
                _ => None,
            })
    }

    pub(crate) fn entity_ids(&self) -> Vec<u128> {
        self.masters
            .iter()
            .map(|m| m.id.get())
            .chain(
                self.masters
                    .iter()
                    .flat_map(|m| m.objects.iter().map(|o| o.id.get())),
            )
            .chain(self.slides.iter().map(|s| s.id.get()))
            .chain(
                self.slides
                    .iter()
                    .flat_map(|s| s.objects.iter().map(|o| o.id.get())),
            )
            .chain(
                self.slides
                    .iter()
                    .flat_map(|s| s.effects.iter().map(|e| e.id.get())),
            )
            .collect()
    }
}

impl Validate for Deck {
    fn validate(&self) -> Result<(), ModelError> {
        if [self.width_pt, self.height_pt]
            .iter()
            .any(|v| !v.is_finite() || *v <= 0.0)
        {
            return Err(ModelError::new("slide size must be finite and positive"));
        }
        let mut seen = BTreeSet::new();
        if self.entity_ids().into_iter().any(|id| !seen.insert(id)) {
            return Err(ModelError::new("duplicate presentation entity ID"));
        }
        let master_ids: BTreeSet<_> = self.masters.iter().map(|m| m.id).collect();
        for master in &self.masters {
            if master.name.trim().is_empty() {
                return Err(ModelError::new("blank master name"));
            }
            for object in &master.objects {
                object.validate()?;
            }
        }
        for slide in &self.slides {
            if slide.master.is_some_and(|id| !master_ids.contains(&id)) {
                return Err(ModelError::new("slide references a missing master"));
            }
            let mut objects = BTreeMap::new();
            for object in &slide.objects {
                object.validate()?;
                objects.insert(object.id, object);
            }
            for effect in &slide.effects {
                let object = objects
                    .get(&effect.target)
                    .ok_or_else(|| ModelError::new("animation target is not on this slide"))?;
                if effect
                    .paragraph
                    .is_some_and(|p| p as usize >= object.paragraphs.len())
                {
                    return Err(ModelError::new("animation paragraph does not exist"));
                }
                if let Animation::Motion(path) = &effect.animation {
                    if path.is_empty() {
                        return Err(ModelError::new("motion path must contain a segment"));
                    }
                    for segment in path {
                        match segment {
                            MotionSegment::Line(p) => p.validate()?,
                            MotionSegment::Cubic(c) => {
                                c.control1.validate()?;
                                c.control2.validate()?;
                                c.end.validate()?;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode, encode};
    fn sample() -> Deck {
        let master = Master {
            id: MasterId::from_u128(20).unwrap(),
            name: "母版".into(),
            background: None,
            objects: vec![],
        };
        let text = SlideObject {
            id: SlideObjectId::from_u128(30).unwrap(),
            kind: ObjectKind::Text(TextRole::Title),
            bounds: Rect {
                x: 20.0,
                y: 30.0,
                width: 100.0,
                height: 20.0,
            },
            rotation_degrees: -3.5,
            fill: None,
            paragraphs: vec![vec![TextRun {
                text: "汇报".into(),
                italic: true,
                ..Default::default()
            }]],
        };
        let effect = Effect {
            id: EffectId::from_u128(40).unwrap(),
            target: text.id,
            paragraph: Some(0),
            animation: Animation::Motion(vec![MotionSegment::Cubic(Cubic {
                control1: Point { x: 0.2, y: -0.3 },
                control2: Point { x: 0.3, y: -0.4 },
                end: Point { x: 0.47, y: 0.06 },
            })]),
            trigger: Trigger::Click,
            delay_ms: 25,
            duration_ms: 1500,
        };
        let slide = Slide {
            id: SlideId::from_u128(10).unwrap(),
            master: Some(master.id),
            background: None,
            objects: vec![text],
            notes: "复核数据".into(),
            transition: Default::default(),
            effects: vec![effect],
        };
        Deck {
            masters: vec![master],
            slides: vec![slide],
            ..Default::default()
        }
    }

    #[test]
    fn native_geometry_rich_text_notes_and_motion_round_trip() {
        let deck = sample();
        let mut buffer = vec![];
        encode(&deck, &mut buffer).unwrap();
        assert_eq!(decode::<Deck>(&buffer[..]).unwrap(), deck);
    }

    #[test]
    fn animation_must_target_existing_paragraph_on_same_slide() {
        let mut deck = sample();
        deck.slides[0].effects[0].paragraph = Some(1);
        assert!(deck.validate().is_err());
        deck.slides[0].effects[0].paragraph = None;
        let object = deck.slides[0].objects.pop().unwrap();
        deck.masters[0].objects.push(object);
        assert!(deck.validate().is_err());
    }

    #[test]
    fn missing_masters_and_nonfinite_geometry_cannot_be_persisted() {
        let mut deck = sample();
        deck.masters.clear();
        assert!(deck.validate().is_err());
        deck.slides[0].master = None;
        deck.slides[0].objects[0].rotation_degrees = f64::NAN;
        assert!(encode(&deck, Vec::new()).is_err());
    }
}
