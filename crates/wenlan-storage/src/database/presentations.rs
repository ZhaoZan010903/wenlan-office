use super::{
    Id,
    content::{entity, packed, payloads},
};
use anyhow::Result;
use rusqlite::{Connection, Transaction, params};
use wenlan_model::{board::*, deck::*, drawing::Point, id::PortId};

fn object_text(o: &SlideObject) -> String {
    o.paragraphs
        .iter()
        .map(|runs| runs.iter().map(|r| r.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn update_object(tx: &Transaction<'_>, doc: &Id, object: &SlideObject) -> Result<()> {
    use wenlan_model::Validate;
    object.validate()?;
    let id = object.id.to_bytes();
    let effects: Vec<Effect> = payloads(
        tx,
        "SELECT payload FROM slide_effects WHERE target_id=?",
        &id,
    )?;
    anyhow::ensure!(
        !effects.iter().any(|e| e
            .paragraph
            .is_some_and(|p| p as usize >= object.paragraphs.len())),
        "object edit removes an animation target"
    );
    let count = tx.execute(
        "UPDATE slide_objects SET payload=?,search_text=? WHERE object_id=? AND doc_id=?",
        params![packed(object)?, object_text(object), id, doc],
    )?;
    anyhow::ensure!(count == 1, "unknown slide object for this document");
    tx.execute("UPDATE slides SET search_text=coalesce((SELECT group_concat(search_text,char(10) ORDER BY order_key,object_id) FROM slide_objects WHERE slide_id=slides.slide_id),'') WHERE slide_id=(SELECT slide_id FROM slide_objects WHERE object_id=?)",[id])?;
    Ok(())
}

pub(super) fn position_node(
    tx: &Transaction<'_>,
    doc: &Id,
    id: &Id,
    x: f64,
    y: f64,
    label: &str,
) -> Result<()> {
    use wenlan_model::Validate;
    let bytes: Vec<u8> = tx.query_row(
        "SELECT payload FROM canvas_nodes WHERE doc_id=? AND node_id=?",
        params![doc, id],
        |r| r.get(0),
    )?;
    let mut node: Node = wenlan_model::parts::decode(bytes.as_slice())?;
    anyhow::ensure!(!node.locked, "node is locked");
    node.bounds.x = x;
    node.bounds.y = y;
    node.bounds.validate()?;
    node.label = label.into();
    tx.execute(
        "UPDATE canvas_nodes SET payload=?,label=? WHERE node_id=?",
        params![packed(&node)?, label, id],
    )?;
    Ok(())
}
fn objects(
    tx: &Transaction<'_>,
    doc: &Id,
    slide: Option<Id>,
    master: Option<Id>,
    objects: &[SlideObject],
) -> Result<()> {
    for (i, o) in objects.iter().enumerate() {
        let id = o.id.to_bytes();
        entity(tx, doc, &id, "slide_object")?;
        tx.execute("INSERT INTO slide_objects(object_id,doc_id,slide_id,master_id,order_key,payload,search_text) VALUES(?,?,?,?,?,?,?)",params![id,doc,slide,master,i as i64,packed(o)?,object_text(o)])?;
    }
    Ok(())
}
pub(super) fn put_deck(tx: &Transaction<'_>, doc: &Id, deck: &Deck) -> Result<()> {
    tx.execute(
        "INSERT INTO decks(doc_id,width_pt,height_pt) VALUES(?,?,?)",
        params![doc, deck.width_pt, deck.height_pt],
    )?;
    for (i, m) in deck.masters.iter().enumerate() {
        let id = m.id.to_bytes();
        entity(tx, doc, &id, "master")?;
        let attrs = Master {
            objects: Vec::new(),
            ..m.clone()
        };
        tx.execute(
            "INSERT INTO slide_masters(master_id,doc_id,name,order_key,payload) VALUES(?,?,?,?,?)",
            params![id, doc, m.name, i as i64, packed(&attrs)?],
        )?;
        objects(tx, doc, None, Some(id), &m.objects)?;
    }
    for (i, s) in deck.slides.iter().enumerate() {
        let id = s.id.to_bytes();
        entity(tx, doc, &id, "slide")?;
        let attrs = Slide {
            objects: Vec::new(),
            effects: Vec::new(),
            notes: String::new(),
            ..s.clone()
        };
        let text = s
            .objects
            .iter()
            .map(object_text)
            .collect::<Vec<_>>()
            .join("\n");
        tx.execute("INSERT INTO slides(slide_id,doc_id,master_id,order_key,notes,search_text,payload) VALUES(?,?,?,?,?,?,?)",params![id,doc,s.master.map(|m|m.to_bytes()),i as i64,s.notes,text,packed(&attrs)?])?;
        objects(tx, doc, Some(id), None, &s.objects)?;
        for (j, e) in s.effects.iter().enumerate() {
            let eid = e.id.to_bytes();
            entity(tx, doc, &eid, "effect")?;
            tx.execute("INSERT INTO slide_effects(effect_id,doc_id,slide_id,target_id,order_key,payload) VALUES(?,?,?,?,?,?)",params![eid,doc,id,e.target.to_bytes(),j as i64,packed(e)?])?;
        }
    }
    Ok(())
}
pub(super) fn deck(conn: &Connection, doc: &Id) -> Result<Deck> {
    let (width_pt, height_pt) = conn.query_row(
        "SELECT width_pt,height_pt FROM decks WHERE doc_id=?",
        [doc],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut masters = payloads::<Master>(
        conn,
        "SELECT payload FROM slide_masters WHERE doc_id=? ORDER BY order_key,master_id",
        doc,
    )?;
    for master in &mut masters {
        master.objects = payloads(
            conn,
            "SELECT payload FROM slide_objects WHERE master_id=? ORDER BY order_key,object_id",
            &master.id.to_bytes(),
        )?;
    }
    let mut slides = payloads::<Slide>(
        conn,
        "SELECT payload FROM slides WHERE doc_id=? ORDER BY order_key,slide_id",
        doc,
    )?;
    for s in &mut slides {
        let id = s.id.to_bytes();
        s.notes = conn.query_row("SELECT notes FROM slides WHERE slide_id=?", [id], |r| {
            r.get(0)
        })?;
        s.objects = payloads(
            conn,
            "SELECT payload FROM slide_objects WHERE slide_id=? ORDER BY order_key,object_id",
            &id,
        )?;
        s.effects = payloads(
            conn,
            "SELECT payload FROM slide_effects WHERE slide_id=? ORDER BY order_key,effect_id",
            &id,
        )?;
    }
    Ok(Deck {
        width_pt,
        height_pt,
        masters,
        slides,
    })
}
pub(super) fn put_board(tx: &Transaction<'_>, doc: &Id, board: &Board) -> Result<()> {
    for (i, g) in board.groups.iter().enumerate() {
        let id = g.id.to_bytes();
        entity(tx, doc, &id, "group")?;
        tx.execute("INSERT INTO canvas_groups(group_id,doc_id,parent_id,order_key,payload) VALUES(?,?,?,?,?)",params![id,doc,g.parent.map(|p|p.to_bytes()),i as i64,packed(g)?])?;
    }
    for (i, n) in board.nodes.iter().enumerate() {
        let id = n.id.to_bytes();
        entity(tx, doc, &id, "node")?;
        let attrs = Node {
            ports: Vec::new(),
            ..n.clone()
        };
        tx.execute("INSERT INTO canvas_nodes(node_id,doc_id,label,lane_id,group_id,order_key,payload) VALUES(?,?,?,?,?,?,?)",params![id,doc,n.label,n.lane.map(|p|p.to_bytes()),n.group.map(|p|p.to_bytes()),i as i64,packed(&attrs)?])?;
        for (j, p) in n.ports.iter().enumerate() {
            let pid = p.id.to_bytes();
            entity(tx, doc, &pid, "port")?;
            tx.execute("INSERT INTO canvas_ports(port_id,doc_id,node_id,order_key,x,y) VALUES(?,?,?,?,?,?)",params![pid,doc,id,j as i64,p.anchor.x,p.anchor.y])?;
        }
    }
    for (i, e) in board.edges.iter().enumerate() {
        let id = e.id.to_bytes();
        entity(tx, doc, &id, "edge")?;
        tx.execute("INSERT INTO canvas_edges(edge_id,doc_id,from_node,from_port,to_node,to_port,order_key,label,payload) VALUES(?,?,?,?,?,?,?,?,?)",params![id,doc,e.from.node.to_bytes(),e.from.port.map(|p|p.to_bytes()),e.to.node.to_bytes(),e.to.port.map(|p|p.to_bytes()),i as i64,e.label,packed(e)?])?;
    }
    for (i, s) in board.strokes.iter().enumerate() {
        let id = s.id.to_bytes();
        entity(tx, doc, &id, "stroke")?;
        tx.execute(
            "INSERT INTO canvas_strokes(stroke_id,doc_id,order_key,payload) VALUES(?,?,?,?)",
            params![id, doc, i as i64, packed(s)?],
        )?;
    }
    Ok(())
}
pub(super) fn board(conn: &Connection, doc: &Id) -> Result<Board> {
    let groups = payloads(
        conn,
        "SELECT payload FROM canvas_groups WHERE doc_id=? ORDER BY order_key,group_id",
        doc,
    )?;
    let mut nodes = payloads::<Node>(
        conn,
        "SELECT payload FROM canvas_nodes WHERE doc_id=? ORDER BY order_key,node_id",
        doc,
    )?;
    for node in &mut nodes {
        let mut q = conn.prepare(
            "SELECT port_id,x,y FROM canvas_ports WHERE node_id=? ORDER BY order_key,port_id",
        )?;
        let mut rows = q.query([node.id.to_bytes()])?;
        while let Some(p) = rows.next()? {
            node.ports.push(Port {
                id: PortId::from_bytes(p.get(0)?)?,
                anchor: Point {
                    x: p.get(1)?,
                    y: p.get(2)?,
                },
            });
        }
    }
    let edges = payloads(
        conn,
        "SELECT payload FROM canvas_edges WHERE doc_id=? ORDER BY order_key,edge_id",
        doc,
    )?;
    let strokes = payloads(
        conn,
        "SELECT payload FROM canvas_strokes WHERE doc_id=? ORDER BY order_key,stroke_id",
        doc,
    )?;
    Ok(Board {
        groups,
        nodes,
        edges,
        strokes,
    })
}
