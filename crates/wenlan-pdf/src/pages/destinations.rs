//! Rebuild navigation against retained page objects. Preserve view parameters,
//! outline attributes/actions, and source label numbering after a permutation.
use super::*;
use lopdf::{StringFormat, dictionary};
use std::collections::BTreeMap;

type NameMap = BTreeMap<Vec<u8>, Vec<u8>>;

fn leaves(
    doc: &Document,
    root: &Object,
    pairs: &[u8],
    out: &mut Vec<(Object, Object)>,
    seen: &mut BTreeSet<ObjectId>,
    depth: usize,
) -> io::Result<()> {
    if depth > 64 {
        return Err(invalid("PDF name/number tree exceeds depth budget"));
    }
    if let Object::Reference(id) = root
        && !seen.insert(*id)
    {
        return Err(invalid("cycle in PDF name/number tree"));
    }
    let d = dict(doc, root)?;
    if let Ok(a) = d.get(pairs) {
        let a = arr(doc, a)?;
        if a.len() % 2 != 0 {
            return Err(invalid("uneven PDF name/number tree leaf"));
        }
        out.extend(a.chunks_exact(2).map(|v| (v[0].clone(), v[1].clone())));
    }
    if let Ok(kids) = d.get(b"Kids") {
        for k in arr(doc, kids)? {
            leaves(doc, k, pairs, out, seen, depth + 1)?;
        }
    }
    Ok(())
}
fn tree(doc: &mut Document, entries: Vec<(Object, Object)>, key: &str) -> ObjectId {
    let mut level = Vec::new();
    for group in entries.chunks(64) {
        let lo = group[0].0.clone();
        let hi = group[group.len() - 1].0.clone();
        let mut d = dictionary! {"Limits"=>vec![lo.clone(),hi.clone()]};
        d.set(
            key,
            group
                .iter()
                .flat_map(|(k, v)| [k.clone(), v.clone()])
                .collect::<Vec<_>>(),
        );
        level.push((lo, hi, doc.add_object(d)));
    }
    while level.len() > 1 {
        level = level
            .chunks(64)
            .map(|group| {
                let lo = group[0].0.clone();
                let hi = group[group.len() - 1].1.clone();
                let kids = group
                    .iter()
                    .map(|x| Object::Reference(x.2))
                    .collect::<Vec<_>>();
                (
                    lo.clone(),
                    hi.clone(),
                    doc.add_object(dictionary! {"Kids"=>kids,"Limits"=>vec![lo,hi]}),
                )
            })
            .collect();
    }
    level[0].2
}
fn key(obj: &Object) -> io::Result<&[u8]> {
    match obj {
        Object::String(v, _) | Object::Name(v) => Ok(v),
        _ => Err(invalid("invalid named destination key")),
    }
}
fn strings(bytes: Vec<u8>) -> Object {
    Object::String(bytes, StringFormat::Hexadecimal)
}
fn local_dest(
    doc: &Document,
    obj: &Object,
    ids: &[ObjectId],
    keep: &BTreeSet<ObjectId>,
    names: &NameMap,
) -> io::Result<Option<Object>> {
    let resolved = doc.dereference(obj).map_err(invalid)?.1;
    if matches!(resolved, Object::String(..) | Object::Name(..)) {
        return Ok(names.get(key(resolved)?).map(|n| strings(n.clone())));
    }
    let value = if let Object::Dictionary(d) = resolved {
        d.get(b"D").map_err(invalid)?
    } else {
        resolved
    };
    let array = arr(doc, value)?;
    let Some(first) = array.first() else {
        return Err(invalid("empty explicit destination"));
    };
    let id = match first {
        Object::Reference(id) => *id,
        Object::Integer(i) => {
            let Some(id) = usize::try_from(*i).ok().and_then(|i| ids.get(i)) else {
                return Ok(None);
            };
            *id
        }
        _ => return Err(invalid("destination does not identify a page")),
    };
    if !keep.contains(&id) {
        return Ok(None);
    }
    let mut values = array.clone();
    values[0] = id.into();
    Ok(Some(Object::Array(values)))
}
fn source_names(doc: &Document, catalog: &Dictionary) -> io::Result<BTreeMap<Vec<u8>, Object>> {
    let mut values = BTreeMap::new();
    if let Ok(legacy) = catalog.get(b"Dests") {
        values.extend(
            dict(doc, legacy)?
                .iter()
                .map(|(k, v)| (k.clone(), v.clone())),
        );
    }
    if let Ok(v) = catalog.get(b"Names")
        && let Ok(dests) = dict(doc, v)?.get(b"Dests")
    {
        let mut entries = Vec::new();
        leaves(doc, dests, b"Names", &mut entries, &mut BTreeSet::new(), 0)?;
        for (k, v) in entries {
            let k = key(&k)?.to_vec();
            if values.insert(k, v).is_some() {
                return Err(invalid(
                    "duplicate named destination across PDF destination dictionaries",
                ));
            }
        }
    }
    Ok(values)
}
struct Outline {
    id: ObjectId,
    children: Vec<Outline>,
    open: bool,
}
fn outlines(
    doc: &Document,
    first: Option<ObjectId>,
    ids: &[ObjectId],
    keep: &BTreeSet<ObjectId>,
    names: &NameMap,
    seen: &mut BTreeSet<ObjectId>,
    depth: usize,
) -> io::Result<Vec<Outline>> {
    if depth > 64 {
        return Err(invalid("outline depth exceeds budget"));
    }
    let mut list = Vec::new();
    let mut next = first;
    while let Some(id) = next {
        if !seen.insert(id) {
            return Err(invalid("cycle or duplicate child in outline"));
        }
        let b = doc.get_dictionary(id).map_err(invalid)?;
        next = b.get(b"Next").ok().map(ref_id).transpose()?;
        let children = outlines(
            doc,
            b.get(b"First").ok().map(ref_id).transpose()?,
            ids,
            keep,
            names,
            seen,
            depth + 1,
        )?;
        let target = if let Ok(v) = b.get(b"Dest") {
            Some(v)
        } else if let Ok(a) = b.get(b"A") {
            let action = dict(doc, a)?;
            if matches!(action.get(b"S").and_then(Object::as_name), Ok(b"GoTo")) {
                action.get(b"D").ok()
            } else {
                None
            }
        } else {
            None
        };
        let live = target
            .map(|v| local_dest(doc, v, ids, keep, names))
            .transpose()?
            .is_none_or(|v| v.is_some());
        if live || !children.is_empty() {
            let open = b
                .get(b"Count")
                .and_then(Object::as_i64)
                .is_ok_and(|c| c > 0);
            list.push(Outline { id, children, open });
        }
    }
    Ok(list)
}
fn relink(doc: &mut Document, parent: ObjectId, children: &[Outline]) -> io::Result<i64> {
    let mut visible = 0;
    for (i, node) in children.iter().enumerate() {
        let nested = relink(doc, node.id, &node.children)?;
        let b = doc.get_dictionary_mut(node.id).map_err(invalid)?;
        b.set("Parent", parent);
        for tag in [b"Prev".as_slice(), b"Next", b"First", b"Last", b"Count"] {
            b.remove(tag);
        }
        if i > 0 {
            b.set("Prev", children[i - 1].id)
        }
        if i + 1 < children.len() {
            b.set("Next", children[i + 1].id)
        }
        if let (Some(f), Some(l)) = (node.children.first(), node.children.last()) {
            b.set("First", f.id);
            b.set("Last", l.id);
            b.set("Count", if node.open { nested } else { -nested });
        }
        visible += 1 + if node.open { nested } else { 0 };
    }
    Ok(visible)
}
fn rewrite_actions(
    doc: &Document,
    o: &mut Object,
    ids: &[ObjectId],
    keep: &BTreeSet<ObjectId>,
    names: &NameMap,
    depth: usize,
) -> io::Result<()> {
    if depth > 128 {
        return Err(invalid("object nesting exceeds budget"));
    }
    let d = match o {
        Object::Dictionary(d) => d,
        Object::Stream(s) => &mut s.dict,
        Object::Array(items) => {
            for i in items {
                rewrite_actions(doc, i, ids, keep, names, depth + 1)?
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    if matches!(d.get(b"S").and_then(Object::as_name), Ok(b"GoTo")) {
        let dest = d
            .get(b"D")
            .ok()
            .map(|v| local_dest(doc, v, ids, keep, names))
            .transpose()?
            .flatten();
        if let Some(v) = dest {
            d.set("D", v)
        } else {
            *o = Object::Null;
            return Ok(());
        }
    }
    if let Ok(target) = d.get(b"Dest") {
        if let Some(v) = local_dest(doc, target, ids, keep, names)? {
            d.set("Dest", v)
        } else {
            d.remove(b"Dest");
        }
    }
    if let Ok(t) = d.get(b"OpenAction") {
        let resolved = doc.dereference(t).map_err(invalid)?.1;
        if !matches!(resolved, Object::Dictionary(_)) {
            if let Some(v) = local_dest(doc, t, ids, keep, names)? {
                d.set("OpenAction", v)
            } else {
                d.remove(b"OpenAction");
            }
        }
    }
    for k in [b"A".as_slice(), b"OpenAction"] {
        if let Ok(v) = d.get(k)
            && let Ok(action) = dict(doc, v)
            && matches!(action.get(b"S").and_then(Object::as_name), Ok(b"GoTo"))
            && action
                .get(b"D")
                .ok()
                .map(|v| local_dest(doc, v, ids, keep, names))
                .transpose()?
                .flatten()
                .is_none()
        {
            d.remove(k);
        } else if let Ok(Object::Reference(r)) = d.get(k)
            && matches!(doc.objects.get(r), Some(Object::Null))
        {
            d.remove(k);
        }
    }
    for (_, value) in d.iter_mut() {
        rewrite_actions(doc, value, ids, keep, names, depth + 1)?;
    }
    Ok(())
}
fn label_rules(doc: &Document, catalog: &Dictionary) -> io::Result<BTreeMap<usize, Dictionary>> {
    let mut rules = BTreeMap::new();
    if let Ok(v) = catalog.get(b"PageLabels") {
        let mut entries = vec![];
        leaves(doc, v, b"Nums", &mut entries, &mut BTreeSet::new(), 0)?;
        for (k, v) in entries {
            let index = usize::try_from(k.as_i64().map_err(invalid)?).map_err(invalid)?;
            if rules.insert(index, dict(doc, &v)?.clone()).is_some() {
                return Err(invalid("duplicate page-label range"));
            }
        }
    }
    Ok(rules)
}
pub(super) fn rebuild(
    doc: &mut Document,
    catalogs: &[ObjectId],
    maps: &[BTreeMap<ObjectId, ObjectId>],
    ids: &[Vec<ObjectId>],
    edits: &PageEdits<'_>,
    keep: &BTreeSet<ObjectId>,
    cancel: &AtomicBool,
) -> io::Result<()> {
    let mut destinations = BTreeMap::new();
    let mut roots = vec![];
    let mut rules = vec![];
    for (s, &catalog) in catalogs.iter().enumerate() {
        cancelled(cancel)?;
        let c = doc.get_dictionary(catalog).map_err(invalid)?;
        let values = source_names(doc, c)?;
        let reserved: BTreeSet<_> = values.keys().cloned().collect();
        let mut next_name = 0;
        let mut names = NameMap::new();
        for (k, old) in values {
            if let Some(dest) = local_dest(doc, &old, &ids[s], keep, &NameMap::new())? {
                let mut target = k.clone();
                if destinations.contains_key(&target) {
                    loop {
                        next_name += 1;
                        target = format!("WenLan_Dest_{}_{}", s + 1, next_name).into_bytes();
                        if !destinations.contains_key(&target) && !reserved.contains(&target) {
                            break;
                        }
                    }
                    // An indirect GoTo action may already have been rewritten when
                    // its referring link is visited. The replacement name is valid too.
                    names.insert(target.clone(), target.clone());
                }
                names.insert(k, target.clone());
                destinations.insert(target, dest);
            }
        }
        rules.push(label_rules(doc, c)?);
        if let Ok(out) = c.get(b"Outlines") {
            let first = dict(doc, out)?.get(b"First").ok().map(ref_id).transpose()?;
            roots.extend(outlines(
                doc,
                first,
                &ids[s],
                keep,
                &names,
                &mut BTreeSet::new(),
                0,
            )?);
        }
        for id in maps[s].values() {
            cancelled(cancel)?;
            if let Some(mut object) = doc.objects.remove(id) {
                rewrite_actions(doc, &mut object, &ids[s], keep, &names, 0)?;
                doc.objects.insert(*id, object);
            }
        }
    }
    let catalog = doc.get_dictionary(catalogs[0]).map_err(invalid)?;
    let mut name_groups = catalog
        .get(b"Names")
        .ok()
        .map(|n| dict(doc, n))
        .transpose()?
        .cloned()
        .unwrap_or_default();
    name_groups.remove(b"Dests");
    if !destinations.is_empty() {
        let pairs = destinations
            .into_iter()
            .map(|(n, v)| (strings(n), v))
            .collect();
        name_groups.set("Dests", tree(doc, pairs, "Names"));
    }
    let outline = if roots.is_empty() {
        None
    } else {
        let parent = doc.new_object_id();
        let count = relink(doc, parent, &roots)?;
        doc.set_object(parent,dictionary!{"Type"=>"Outlines","First"=>roots[0].id,"Last"=>roots[roots.len()-1].id,"Count"=>count});
        Some(parent)
    };
    let labels = if rules.iter().all(BTreeMap::is_empty) {
        None
    } else {
        let mut entries = vec![];
        for (i, slot) in edits.slots.iter().enumerate() {
            let rule = rules[slot.source].range(..=slot.page).next_back();
            let (start, mut label) = rule
                .map(|(&n, d)| (n, d.clone()))
                .unwrap_or_else(|| (0, dictionary! {"S"=>"D"}));
            if label.has(b"S") {
                let initial = label.get(b"St").and_then(Object::as_i64).unwrap_or(1);
                if initial < 1 {
                    return Err(invalid("invalid page-label start"));
                }
                let number = initial
                    .checked_add((slot.page - start) as i64)
                    .ok_or_else(|| invalid("page label overflow"))?;
                label.set("St", number);
            }
            entries.push((Object::Integer(i as i64), Object::Dictionary(label)));
        }
        Some(tree(doc, entries, "Nums"))
    };
    let root = doc.catalog_mut().map_err(invalid)?;
    for k in [b"Dests".as_slice(), b"Names", b"Outlines", b"PageLabels"] {
        root.remove(k);
    }
    if name_groups.iter().next().is_some() {
        root.set("Names", name_groups)
    }
    if let Some(v) = outline {
        root.set("Outlines", v);
    }
    if let Some(v) = labels {
        root.set("PageLabels", v);
    }
    Ok(())
}
