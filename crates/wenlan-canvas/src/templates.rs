//! Editable templates. Every instance uses the caller's ID source.
use crate::{
    Ids, LaneOrientation, shapes,
    tools::{Command, Editor},
};
use std::io;
use wenlan_model::{board::Shape, drawing::Rect, id::NodeId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template {
    Basic,
    Handoff,
    VerticalHandoff,
    BpmnApproval,
}
pub fn insert(editor: &mut Editor, ids: &mut Ids, template: Template) -> io::Result<Vec<NodeId>> {
    let (commands, nodes) = commands(editor.scene(), ids, template)?;
    editor.transact(commands)?;
    Ok(nodes)
}
pub(crate) fn commands(
    scene: &crate::Scene,
    ids: &mut Ids,
    template: Template,
) -> io::Result<(Vec<Command>, Vec<NodeId>)> {
    let bounds = shapes::bounds(scene);
    let (left, top) = if scene.board.nodes.is_empty() && scene.board.strokes.is_empty() {
        (24., 24.)
    } else {
        (bounds.x + bounds.width + 40., bounds.y + 24.)
    };
    let mut commands = vec![];
    let mut nodes = vec![];
    let mut add = |kind, label, x, y, width, height, lane| -> io::Result<NodeId> {
        let mut n = shapes::node(
            ids,
            kind,
            label,
            Rect {
                x: left + x,
                y: top + y,
                width,
                height,
            },
        )?;
        n.lane = lane;
        let id = n.id;
        commands.push(Command::AddNode(n));
        nodes.push(id);
        Ok(id)
    };
    let links = match template {
        Template::Basic => {
            let a = add(Shape::Process, "发起申请", 0., 70., 156., 64., None)?;
            let b = add(Shape::Decision, "审批通过？", 216., 54., 180., 96., None)?;
            let c = add(Shape::Terminator, "完成", 470., 10., 156., 56., None)?;
            let d = add(Shape::Process, "修改并重提", 470., 155., 156., 64., None)?;
            vec![(a, b, ""), (b, c, "是"), (b, d, "否")]
        }
        Template::Handoff => {
            let l = add(Shape::Lane, "发起方", 0., 0., 640., 142., None)?;
            let k = add(Shape::Lane, "承接方", 0., 162., 640., 142., None)?;
            let a = add(Shape::Process, "提交资料", 28., 52., 156., 64., Some(l))?;
            let b = add(Shape::Process, "接收并核对", 236., 214., 156., 64., Some(k))?;
            let c = add(
                Shape::Terminator,
                "交付结果",
                445.,
                214.,
                156.,
                56.,
                Some(k),
            )?;
            vec![(a, b, ""), (b, c, "")]
        }
        Template::VerticalHandoff => {
            let l = add(Shape::Lane, "发起方", 0., 0., 206., 420., None)?;
            let k = add(Shape::Lane, "承接方", 222., 0., 206., 420., None)?;
            let a = add(Shape::Process, "提交资料", 25., 90., 156., 64., Some(l))?;
            let b = add(Shape::Process, "接收资料", 247., 185., 156., 64., Some(k))?;
            let c = add(Shape::Terminator, "归档", 247., 315., 156., 56., Some(k))?;
            commands.push(Command::SetLaneOrientation(l, LaneOrientation::Vertical));
            commands.push(Command::SetLaneOrientation(k, LaneOrientation::Vertical));
            vec![(a, b, ""), (b, c, "")]
        }
        Template::BpmnApproval => {
            let a = add(Shape::BpmnEvent, "开始", 0., 65., 52., 52., None)?;
            let b = add(Shape::BpmnTask, "审核申请", 104., 56., 150., 70., None)?;
            let c = add(Shape::BpmnGateway, "通过？", 324., 49., 84., 84., None)?;
            let d = add(Shape::BpmnEndEvent, "结束", 488., 65., 52., 52., None)?;
            let e = add(
                Shape::BpmnIntermediateEvent,
                "待补充",
                337.,
                210.,
                58.,
                58.,
                None,
            )?;
            let f = add(Shape::BpmnDataObject, "申请表", 150., 174., 65., 80., None)?;
            vec![
                (a, b, ""),
                (b, c, ""),
                (c, d, "是"),
                (c, e, "否"),
                (e, b, "补充材料"),
                (f, b, "附件"),
            ]
        }
    };
    for (from, to, label) in links {
        commands.push(Command::Connect(shapes::edge(ids, from, to, label)?));
    }
    Ok((commands, nodes))
}
