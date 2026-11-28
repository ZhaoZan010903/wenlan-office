use super::model::{IdMap, array, required, text};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use wenlan_model::{
    board::*,
    deck::*,
    document::TextRun,
    drawing::{ColorToken, Paint, Point, Rect, Rgba},
    id::*,
};

fn color(v: &Value) -> Option<Paint> {
    let s = v.as_str()?.trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    Some(Paint::Authored(Rgba::rgb(
        (n >> 16) as u8,
        (n >> 8) as u8,
        n as u8,
    )))
}
fn num(v: &Value, key: &str, default: f64) -> f64 {
    v[key].as_f64().unwrap_or(default)
}

pub(super) fn board(c: &Value, scope: &str, ids: &mut IdMap) -> Result<Board> {
    let mut board = Board::default();
    for n in array(c, "nodes")? {
        let shape = match required(n, "type")? {
            "process" => Shape::Process,
            "decision" => Shape::Decision,
            "terminal" => Shape::Terminator,
            "lane" => Shape::Lane,
            "text" => Shape::Text,
            "note" => Shape::Note,
            _ => bail!("unrecognized canvas shape"),
        };
        board.nodes.push(Node {
            id: NodeId::from_u128(ids.get("node", scope, required(n, "id")?))?,
            shape,
            label: text(n, "label").into(),
            bounds: Rect {
                x: num(n, "x", 0.),
                y: num(n, "y", 0.),
                width: n["w"].as_f64().context("missing node width")?,
                height: n["h"].as_f64().context("missing node height")?,
            },
            ports: vec![],
            lane: None,
            group: None,
            locked: false,
            fill: color(&n["fill"]),
        });
    }
    let lanes: Vec<_> = board
        .nodes
        .iter()
        .filter(|n| n.shape == Shape::Lane)
        .map(|n| (n.id, n.bounds))
        .collect();
    for n in board.nodes.iter_mut().filter(|n| n.shape != Shape::Lane) {
        let x = n.bounds.x + n.bounds.width / 2.;
        let y = n.bounds.y + n.bounds.height / 2.;
        n.lane = lanes
            .iter()
            .find(|(_, b)| x >= b.x && x <= b.x + b.width && y >= b.y && y <= b.y + b.height)
            .map(|l| l.0);
    }
    for e in array(c, "edges")? {
        board.edges.push(Edge {
            id: EdgeId::from_u128(ids.get("edge", scope, required(e, "id")?))?,
            from: Endpoint {
                node: NodeId::from_u128(ids.get("node", scope, required(e, "from")?))?,
                port: None,
            },
            to: Endpoint {
                node: NodeId::from_u128(ids.get("node", scope, required(e, "to")?))?,
                port: None,
            },
            label: text(e, "label").into(),
            waypoints: vec![],
            group: None,
            locked: false,
        });
    }
    for s in array(c, "strokes")? {
        let points = array(s, "points")?
            .iter()
            .map(|p| {
                Ok(Point {
                    x: p[0].as_f64().context("invalid stroke x")?,
                    y: p[1].as_f64().context("invalid stroke y")?,
                })
            })
            .collect::<Result<_>>()?;
        board.strokes.push(Stroke {
            id: StrokeId::from_u128(ids.get("stroke", scope, required(s, "id")?))?,
            points,
            width: 2.,
            ink: color(&s["color"]).unwrap_or(Paint::Theme(ColorToken::Text)),
            group: None,
            locked: false,
        });
    }
    Ok(board)
}

fn paragraphs(input: &str, baseline: &Value, runs: &[Value]) -> Result<Vec<Vec<TextRun>>> {
    let original: Vec<u16> = input.encode_utf16().collect();
    let mut parts = vec![vec![]];
    let mut at = 0;
    let mut put = |start: usize, end: usize, style: &Value| -> Result<()> {
        let s = String::from_utf16(&original[start..end])?;
        for (i, part) in s.split('\n').enumerate() {
            if i > 0 {
                parts.push(vec![]);
            }
            if part.is_empty() {
                continue;
            }
            let prop = |k: &str| {
                style
                    .get(k)
                    .or_else(|| baseline.get(k))
                    .unwrap_or(&Value::Null)
            };
            parts
                .last_mut()
                .context("missing text paragraph")?
                .push(TextRun {
                    text: part.into(),
                    bold: prop("bold") == true,
                    italic: prop("italic") == true,
                    underline: prop("underline") == true,
                    font: prop("fontFace").as_str().map(str::to_owned),
                    size_millipoints: prop("fontSize")
                        .as_f64()
                        .map(|n| (n * 1000.).round() as u32),
                    foreground: color(prop("color")),
                    link: None,
                });
        }
        Ok(())
    };
    for run in runs {
        let from = usize::try_from(run["from"].as_u64().context("invalid run start")?)?;
        let to = usize::try_from(run["to"].as_u64().context("invalid run end")?)?;
        ensure!(
            at <= from && from <= to && to <= original.len(),
            "invalid slide run interval"
        );
        put(at, from, &Value::Null)?;
        put(from, to, &run["style"])?;
        at = to;
    }
    put(at, original.len(), &Value::Null)?;
    Ok(parts)
}

fn slide_obj(
    key: &str,
    kind: ObjectKind,
    s: &Value,
    fallback: [f64; 4],
    scope: &str,
    ids: &mut IdMap,
) -> Result<SlideObject> {
    Ok(SlideObject {
        id: SlideObjectId::from_u128(ids.get("slide-object", scope, key))?,
        kind,
        bounds: Rect {
            x: num(s, "x", fallback[0]) * 960.,
            y: num(s, "y", fallback[1]) * 540.,
            width: num(s, "w", fallback[2]) * 960.,
            height: num(s, "h", fallback[3]) * 540.,
        },
        rotation_degrees: num(s, "rotation", 0.),
        fill: color(&s["fill"]),
        paragraphs: paragraphs(text(s, "text"), s, array(s, "runs")?)?,
    })
}

fn motion(raw: &str) -> Result<Vec<MotionSegment>> {
    // The old editor serializes SVG-like absolute M, L, C, Z and E tokens.
    let mut spaced = String::new();
    for c in raw.chars() {
        if matches!(c, 'M' | 'L' | 'C' | 'Z' | 'E') {
            spaced.push(' ');
            spaced.push(c);
            spaced.push(' ')
        } else if c == ',' {
            spaced.push(' ')
        } else {
            spaced.push(c)
        }
    }
    let mut t = spaced.split_whitespace();
    ensure!(t.next() == Some("M"), "motion lacks origin");
    fn point<'a>(t: &mut impl Iterator<Item = &'a str>) -> Result<Point> {
        Ok(Point {
            x: t.next().context("missing x")?.parse()?,
            y: t.next().context("missing y")?.parse()?,
        })
    }
    let origin = point(&mut t)?;
    ensure!(
        origin.x == 0. && origin.y == 0.,
        "unsupported motion origin"
    );
    let mut result = Vec::new();
    loop {
        match t.next().context("motion lacks E")? {
            "E" => {
                ensure!(t.next().is_none(), "trailing motion tokens");
                break;
            }
            "L" => result.push(MotionSegment::Line(point(&mut t)?)),
            "C" => result.push(MotionSegment::Cubic(Cubic {
                control1: point(&mut t)?,
                control2: point(&mut t)?,
                end: point(&mut t)?,
            })),
            "Z" => result.push(MotionSegment::Line(origin)),
            _ => bail!("invalid motion opcode"),
        }
    }
    Ok(result)
}

pub(super) fn deck(c: &Value, scope: &str, ids: &mut IdMap) -> Result<Deck> {
    let mut deck = Deck::default();
    for m in array(c, "masters")? {
        let id = MasterId::from_u128(ids.get("master", scope, required(m, "id")?))?;
        let mut objects = vec![];
        for o in array(m, "labels")? {
            objects.push(slide_obj(
                required(o, "id")?,
                ObjectKind::Text(TextRole::TextBox),
                o,
                [0., 0., 0.2, 0.1],
                &id.to_string(),
                ids,
            )?);
        }
        deck.masters.push(Master {
            id,
            name: m["name"].as_str().unwrap_or("母版").into(),
            background: color(&m["background"]),
            objects,
        });
    }
    let blank = [json!({"id":"first","layout":"cover","title":"","body":"","side":"","notes":""})];
    let mut slides = array(c, "slides")?;
    if slides.is_empty() {
        slides = &blank;
    }
    for s in slides {
        let id = SlideId::from_u128(ids.get("slide", scope, required(s, "id")?))?;
        let ss = id.to_string();
        let master = s["masterId"]
            .as_str()
            .map(|k| MasterId::from_u128(ids.get("master", scope, k)))
            .transpose()?
            .or_else(|| deck.masters.first().map(|m| m.id));
        let mut objects = Vec::new();
        let layout = text(s, "layout");
        for (key, role, geom) in [
            (
                "title",
                TextRole::Title,
                [
                    0.07,
                    if layout == "cover" { 0.29 } else { 0.11 },
                    0.86,
                    if layout == "cover" { 0.27 } else { 0.18 },
                ],
            ),
            (
                "body",
                TextRole::Body,
                [
                    0.07,
                    if layout == "cover" { 0.62 } else { 0.36 },
                    if matches!(layout, "columns" | "image") {
                        0.4
                    } else {
                        0.86
                    },
                    if layout == "cover" { 0.26 } else { 0.53 },
                ],
            ),
            ("side", TextRole::Body, [0.53, 0.36, 0.4, 0.53]),
        ] {
            if key == "side" && layout != "columns" {
                continue;
            }
            let mut obj = slide_obj(
                key,
                ObjectKind::Text(role),
                if key == "title" {
                    &s["titleBox"]
                } else {
                    &Value::Null
                },
                geom,
                &ss,
                ids,
            )?;
            obj.paragraphs = paragraphs(
                text(s, key),
                &s["fieldFormats"][key],
                s["fieldRuns"][key]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or(&[]),
            )?;
            objects.push(obj);
        }
        if !s["image"].is_null() {
            let asset = AssetId::from_u128(ids.get("image", &ss, "image"))?;
            let mut pic = slide_obj(
                "image",
                ObjectKind::Picture(asset),
                &s["image"],
                [0.53, 0.36, 0.4, 0.53],
                &ss,
                ids,
            )?;
            pic.paragraphs.clear();
            objects.push(pic);
        }
        for shape in array(s, "shapes")? {
            let kind = match text(shape, "kind") {
                "ellipse" => AutoShape::Ellipse,
                "roundRect" => AutoShape::RoundRectangle,
                "triangle" => AutoShape::Triangle,
                "diamond" => AutoShape::Diamond,
                "rightArrow" => AutoShape::Arrow,
                "rect" => AutoShape::Rectangle,
                _ => bail!("invalid presentation shape"),
            };
            objects.push(slide_obj(
                required(shape, "id")?,
                ObjectKind::Shape(kind),
                shape,
                [0.35, 0.36, 0.26, 0.22],
                &ss,
                ids,
            )?);
        }
        for box_ in array(s, "textBoxes")? {
            objects.push(slide_obj(
                required(box_, "id")?,
                ObjectKind::Text(TextRole::TextBox),
                box_,
                [0.12, 0.45, 0.38, 0.15],
                &ss,
                ids,
            )?);
        }
        let mut effects = Vec::new();
        for a in array(s, "animations")? {
            let target =
                SlideObjectId::from_u128(ids.get("slide-object", &ss, required(a, "target")?))?;
            let kind = match required(a, "effect")? {
                "appear" => Animation::Effect(ObjectEffect::Appear),
                "fade" => Animation::Effect(ObjectEffect::Fade),
                "wipe" => Animation::Effect(ObjectEffect::Wipe),
                "fly" => Animation::Effect(ObjectEffect::FlyIn),
                "spin" => Animation::Effect(ObjectEffect::Spin),
                "motion" => Animation::Motion(vec![MotionSegment::Line(Point {
                    x: num(a, "dx", 0.25),
                    y: num(a, "dy", 0.),
                })]),
                "path" => Animation::Motion(motion(required(a, "path")?)?),
                _ => bail!("invalid effect"),
            };
            let para = objects
                .iter()
                .find(|o| o.id == target)
                .context("missing animation object")?
                .paragraphs
                .len();
            let split = a["byParagraph"] == true;
            let key = required(a, "id")?;
            for p in 0..if split { para } else { 1 } {
                let animation_key = if p == 0 {
                    key.into()
                } else {
                    format!("{key}/paragraph/{p}")
                };
                effects.push(Effect {
                    id: EffectId::from_u128(ids.get("effect", &ss, &animation_key))?,
                    target,
                    paragraph: if split { Some(p.try_into()?) } else { None },
                    trigger: if p > 0 {
                        Trigger::Click
                    } else {
                        match text(a, "trigger") {
                            "after" => Trigger::AfterPrevious,
                            "with" => Trigger::WithPrevious,
                            _ => Trigger::Click,
                        }
                    },
                    delay_ms: num(a, if p > 0 { "paragraphDelay" } else { "delay" }, 0.) as u32,
                    duration_ms: num(a, "duration", 500.) as u32,
                    animation: kind.clone(),
                });
            }
        }
        let t = &s["transition"];
        deck.slides.push(Slide {
            id,
            master,
            background: color(&s["background"]),
            objects,
            notes: text(s, "notes").into(),
            transition: Transition {
                effect: match text(t, "effect") {
                    "fade" => TransitionEffect::Fade,
                    "cut" => TransitionEffect::Cut,
                    _ => TransitionEffect::None,
                },
                duration_ms: match text(t, "speed") {
                    "slow" => 1000,
                    "med" => 650,
                    _ => 350,
                },
                advance_on_click: t["click"] != false,
                advance_after_ms: t["afterMs"].as_u64().map(u32::try_from).transpose()?,
            },
            effects,
        });
    }
    Ok(deck)
}
