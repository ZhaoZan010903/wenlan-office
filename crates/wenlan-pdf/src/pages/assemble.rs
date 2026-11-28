use super::*;
use lopdf::dictionary;
use std::collections::BTreeMap;

pub(super) fn build(
    edits: &PageEdits<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize, usize),
) -> io::Result<Document> {
    let first = edits.sources[0];
    let limits = first.limits;
    let count = edits
        .sources
        .iter()
        .try_fold(0usize, |n, s| n.checked_add(s.parsed.objects.len()))
        .ok_or_else(|| invalid("PDF object count overflow"))?;
    let added: usize = edits.slots.iter().map(|p| p.additions.len()).sum();
    if count.saturating_add(added.saturating_mul(2)) > limits.max_objects
        || edits.len() > limits.max_pages
    {
        return Err(invalid("edited PDF exceeds object or page budget"));
    }
    // All input documents already have their own bounded parse. Bound aggregate
    // stream data before allocating a second object graph for this transaction.
    let mut bytes = 0usize;
    for source in &edits.sources {
        for value in source.parsed.objects.values() {
            cancelled(cancel)?;
            if let Object::Stream(s) = value {
                bytes = bytes.saturating_add(s.content.len());
            }
        }
    }
    if bytes > limits.max_input_bytes {
        return Err(invalid("merged streams exceed document budget"));
    }
    let mut doc = first.parsed.clone();
    let first_map: BTreeMap<_, _> = doc.objects.keys().map(|&id| (id, id)).collect();
    let mut maps = vec![first_map];
    let mut catalogs = vec![
        doc.trailer
            .get(b"Root")
            .and_then(Object::as_reference)
            .map_err(invalid)?,
    ];
    for source in &edits.sources[1..] {
        if doc
            .max_id
            .checked_add(u32::try_from(source.parsed.objects.len()).map_err(invalid)?)
            .is_none()
        {
            return Err(invalid("merged PDF object id overflow"));
        }
        let map: BTreeMap<_, _> = source
            .parsed
            .objects
            .keys()
            .map(|&old| (old, doc.new_object_id()))
            .collect();
        for (old, object) in &source.parsed.objects {
            cancelled(cancel)?;
            let mut copy = object.clone();
            translate(&mut copy, &map, 0)?;
            doc.objects.insert(map[old], copy);
        }
        let catalog = source
            .parsed
            .trailer
            .get(b"Root")
            .and_then(Object::as_reference)
            .map_err(invalid)?;
        catalogs.push(
            *map.get(&catalog)
                .ok_or_else(|| invalid("unresolved donor catalog"))?,
        );
        maps.push(map);
        if doc.version < source.parsed.version {
            doc.version = source.parsed.version.clone();
        }
    }
    let ids: Vec<Vec<ObjectId>> = edits
        .sources
        .iter()
        .zip(&maps)
        .map(|(s, m)| s.pages.iter().map(|p| m[&p.object]).collect())
        .collect();
    let ordered: Vec<_> = edits.slots.iter().map(|s| ids[s.source][s.page]).collect();
    let restructure = edits.sources.len() != 1 || ordered != ids[0];
    let keep: BTreeSet<_> = ordered.iter().copied().collect();
    let mut forbidden: BTreeSet<_> = ids
        .iter()
        .flatten()
        .copied()
        .filter(|id| !keep.contains(id))
        .collect();
    if edits.sources.iter().any(|s| s.is_signed()) {
        strip_signatures(&mut doc, &catalogs, &mut forbidden)?;
    }
    if restructure {
        validate_catalogs(&doc, &catalogs)?;
        let new_root = doc.new_object_id();
        for id in &ordered {
            cancelled(cancel)?;
            let mut page = doc.get_dictionary(*id).map_err(invalid)?.clone();
            for name in [
                b"MediaBox".as_slice(),
                b"CropBox",
                b"Resources",
                b"Rotate",
                b"UserUnit",
            ] {
                if !page.has(name)
                    && let Some(v) = inherit(&doc, *id, name)?
                {
                    page.set(name, v);
                }
            }
            page.set("Parent", new_root);
            doc.objects.insert(*id, Object::Dictionary(page));
        }
        destinations::rebuild(&mut doc, &catalogs, &maps, &ids, edits, &keep, cancel)?;
        doc.objects.insert(new_root,Object::Dictionary(dictionary!{"Type"=>"Pages","Count"=>i64::try_from(ordered.len()).map_err(invalid)?,"Kids"=>ordered.iter().copied().map(Object::Reference).collect::<Vec<_>>()}));
        doc.catalog_mut().map_err(invalid)?.set("Pages", new_root);
        // Old page-tree nodes must never re-enter the new tree through a stale link.
        forbidden.extend(doc.objects.iter().filter_map(|(id, o)| {
            (Some(b"Pages".as_slice()) == o.as_dict().ok().and_then(|d| d.get_type().ok())
                && *id != new_root)
                .then_some(*id)
        }));
    }
    let mut annotation_ids = BTreeSet::new();
    for (i, (slot, page)) in edits.slots.iter().zip(ordered).enumerate() {
        cancelled(cancel)?;
        if slot.turn != 0 {
            let original = inherit(&doc, page, b"Rotate")?
                .map(|v| {
                    doc.dereference(&v)
                        .and_then(|(_, n)| n.as_i64())
                        .map_err(invalid)
                })
                .transpose()?
                .unwrap_or(0);
            doc.get_dictionary_mut(page).map_err(invalid)?.set(
                "Rotate",
                (original.rem_euclid(360) + i64::from(slot.turn)).rem_euclid(360),
            );
        }
        if restructure || !slot.additions.is_empty() || !forbidden.is_empty() {
            update_annotations(
                &mut doc,
                page,
                &slot.additions,
                &forbidden,
                &mut annotation_ids,
            )?;
        }
        progress(i + 1, edits.len() + 1);
    }
    if !forbidden.is_empty() {
        for obj in doc.objects.values_mut() {
            cancelled(cancel)?;
            remove_refs(obj, &forbidden, 0)?;
        }
    }
    doc.prune_objects();
    if doc.objects.len() > limits.max_objects || doc.max_id as usize > limits.max_objects {
        return Err(invalid("edited document exceeds object budget"));
    }
    cancelled(cancel)?;
    Ok(doc)
}
fn translate(obj: &mut Object, map: &BTreeMap<ObjectId, ObjectId>, depth: usize) -> io::Result<()> {
    if depth > 128 {
        return Err(invalid("excessive direct PDF object depth"));
    }
    match obj {
        Object::Reference(id) => {
            *id = *map
                .get(id)
                .ok_or_else(|| invalid("dangling donor object reference"))?
        }
        Object::Array(a) => {
            for child in a {
                translate(child, map, depth + 1)?;
            }
        }
        Object::Dictionary(d) => {
            for (_, child) in d.iter_mut() {
                translate(child, map, depth + 1)?;
            }
        }
        Object::Stream(s) => {
            for (_, child) in s.dict.iter_mut() {
                translate(child, map, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}
pub(super) fn inherit(doc: &Document, id: ObjectId, key: &[u8]) -> io::Result<Option<Object>> {
    let mut current = id;
    let mut seen = BTreeSet::new();
    loop {
        if !seen.insert(current) || seen.len() > 128 {
            return Err(invalid("cyclic or excessive page parent chain"));
        }
        let d = doc.get_dictionary(current).map_err(invalid)?;
        if let Ok(v) = d.get(key) {
            return Ok(Some(v.clone()));
        }
        let Ok(parent) = d.get(b"Parent") else {
            return Ok(None);
        };
        current = ref_id(parent)?;
    }
}
fn validate_catalogs(doc: &Document, catalogs: &[ObjectId]) -> io::Result<()> {
    for (i, id) in catalogs.iter().enumerate() {
        let catalog = doc.get_dictionary(*id).map_err(invalid)?;
        if catalog.has(b"StructTreeRoot") || catalog.has(b"Threads") {
            return Err(invalid(
                "reorganizing tagged structure or article threads requires rebuilding their page associations",
            ));
        }
        if let Ok(form) = catalog.get(b"AcroForm") {
            let d = dict(doc, form)?;
            if d.has(b"XFA")
                || d.get(b"Fields")
                    .ok()
                    .map(|v| arr(doc, v))
                    .transpose()?
                    .is_some_and(|v| !v.is_empty())
            {
                return Err(invalid(
                    "reorganizing interactive forms requires re-binding form fields",
                ));
            }
        }
        if i != 0 {
            if catalog.has(b"OCProperties") || catalog.has(b"Collection") {
                return Err(invalid(
                    "donor has document-wide layers or portfolio dependencies",
                ));
            }
            if let Ok(names) = catalog.get(b"Names")
                && dict(doc, names)?
                    .iter()
                    .any(|(k, _)| k.as_slice() != b"Dests")
            {
                return Err(invalid(
                    "donor contains non-destination name trees requiring reconciliation",
                ));
            }
        }
    }
    Ok(())
}
fn is_blocked(obj: &Object, forbidden: &BTreeSet<ObjectId>) -> bool {
    matches!(obj,Object::Reference(id) if forbidden.contains(id))
}
fn remove_refs(obj: &mut Object, forbidden: &BTreeSet<ObjectId>, depth: usize) -> io::Result<()> {
    if depth > 128 {
        return Err(invalid("excessive direct object depth"));
    }
    if is_blocked(obj, forbidden) {
        *obj = Object::Null;
        return Ok(());
    }
    match obj {
        Object::Array(v) => {
            v.retain(|x| !is_blocked(x, forbidden));
            for child in v {
                remove_refs(child, forbidden, depth + 1)?;
            }
        }
        Object::Dictionary(d) => remove_dict_refs(d, forbidden, depth)?,
        Object::Stream(s) => remove_dict_refs(&mut s.dict, forbidden, depth)?,
        _ => {}
    }
    Ok(())
}
fn remove_dict_refs(
    d: &mut Dictionary,
    forbidden: &BTreeSet<ObjectId>,
    depth: usize,
) -> io::Result<()> {
    let keys: Vec<_> = d
        .iter()
        .filter(|(_, v)| is_blocked(v, forbidden))
        .map(|(k, _)| k.clone())
        .collect();
    for k in keys {
        d.remove(&k);
    }
    for (_, v) in d.iter_mut() {
        remove_refs(v, forbidden, depth + 1)?;
    }
    Ok(())
}
fn update_annotations(
    doc: &mut Document,
    page: ObjectId,
    additions: &[Arc<Annotation>],
    forbidden: &BTreeSet<ObjectId>,
    owners: &mut BTreeSet<ObjectId>,
) -> io::Result<()> {
    let page_dict = doc.get_dictionary(page).map_err(invalid)?;
    let previous = page_dict
        .get(b"Annots")
        .ok()
        .map(|v| arr(doc, v))
        .transpose()?
        .cloned()
        .unwrap_or_default();
    if previous.is_empty() && additions.is_empty() {
        return Ok(());
    }
    let mut updated = vec![];
    for annot in previous {
        if is_blocked(&annot, forbidden) {
            continue;
        }
        let id = match annot {
            Object::Reference(id) => id,
            Object::Dictionary(d) => doc.add_object(d),
            _ => return Err(invalid("invalid page annotation")),
        };
        if !owners.insert(id) {
            return Err(invalid("annotation has more than one page attachment"));
        }
        let prior = doc.get_dictionary_mut(id).map_err(invalid)?;
        if matches!(prior.get(b"FT").and_then(Object::as_name), Ok(b"Sig")) {
            continue;
        }
        prior.set("P", page);
        updated.push(Object::Reference(id));
    }
    for a in additions {
        updated.push(Object::Reference(annotations::write(doc, page, a)?));
    }
    doc.get_dictionary_mut(page)
        .map_err(invalid)?
        .set("Annots", updated);
    Ok(())
}
fn strip_signatures(
    doc: &mut Document,
    catalogs: &[ObjectId],
    forbidden: &mut BTreeSet<ObjectId>,
) -> io::Result<()> {
    // PDF dictionary values can refer to indirect names. Capture those ids
    // before mutating the graph so the recognition rule also works for direct
    // dictionaries embedded in a field array.
    let names: BTreeSet<_> = doc
        .objects
        .iter()
        .filter_map(|(&id, o)| {
            (matches!(o, Object::Name(_) | Object::Reference(_))
                && doc
                    .dereference(o)
                    .and_then(|(_, v)| v.as_name())
                    .is_ok_and(|n| matches!(n, b"Sig" | b"DocTimeStamp")))
            .then_some(id)
        })
        .collect();
    fn signature(d: &Dictionary, names: &BTreeSet<ObjectId>) -> bool {
        d.has(b"ByteRange")
            || [b"Type".as_slice(), b"FT"].iter().any(|k| {
                d.get(k).is_ok_and(|v| match v {
                    Object::Reference(id) => names.contains(id),
                    Object::Name(n) => matches!(n.as_slice(), b"Sig" | b"DocTimeStamp"),
                    _ => false,
                })
            })
    }
    let mut fields: Vec<_> = doc
        .objects
        .iter()
        .filter_map(|(id, o)| {
            o.as_dict()
                .is_ok_and(|d| signature(d, &names))
                .then_some(*id)
        })
        .collect();
    while let Some(id) = fields.pop() {
        if !forbidden.insert(id) {
            continue;
        }
        if let Ok(d) = doc.get_dictionary(id)
            && let Ok(k) = d.get(b"Kids")
        {
            fields.extend(arr(doc, k)?.iter().filter_map(|v| v.as_reference().ok()));
        }
    }
    for &id in catalogs {
        let d = doc.get_dictionary_mut(id).map_err(invalid)?;
        d.remove(b"Perms");
        d.remove(b"DSS");
        let form = d.get(b"AcroForm").ok().cloned();
        if let Some(form) = form {
            let mut f = dict(doc, &form)?.clone();
            f.remove(b"SigFlags");
            let mut entries = f
                .get(b"Fields")
                .ok()
                .map(|v| arr(doc, v))
                .transpose()?
                .cloned()
                .unwrap_or_default();
            entries.retain(|v| {
                !is_blocked(v, forbidden) && !v.as_dict().is_ok_and(|d| signature(d, &names))
            });
            if entries.is_empty() {
                doc.get_dictionary_mut(id)
                    .map_err(invalid)?
                    .remove(b"AcroForm");
            } else {
                f.set("Fields", entries);
                doc.get_dictionary_mut(id)
                    .map_err(invalid)?
                    .set("AcroForm", f);
            }
        }
    }
    // A direct signature dictionary can legally occur as a field value.
    fn clear_direct(obj: &mut Object, names: &BTreeSet<ObjectId>, depth: usize) -> io::Result<()> {
        if depth > 128 {
            return Err(invalid("signature tree is too deep"));
        }
        match obj {
            Object::Dictionary(d) if signature(d, names) => *obj = Object::Null,
            Object::Array(a) => {
                for o in a {
                    clear_direct(o, names, depth + 1)?;
                }
            }
            Object::Dictionary(d) => {
                for (_, o) in d.iter_mut() {
                    clear_direct(o, names, depth + 1)?;
                }
            }
            Object::Stream(s) => {
                for (_, o) in s.dict.iter_mut() {
                    clear_direct(o, names, depth + 1)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    for (id, v) in &mut doc.objects {
        if !forbidden.contains(id) {
            clear_direct(v, &names, 0)?;
        }
    }
    Ok(())
}
