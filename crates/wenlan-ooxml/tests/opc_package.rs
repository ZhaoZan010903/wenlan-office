use std::{
    collections::BTreeSet,
    io::{self, Cursor, Read, Write},
};
use wenlan_ooxml::opc::{Limits, Package, Parts, verify_unchanged};

#[test]
fn transactional_removal_keeps_internal_fragments_and_refuses_dangling_targets() {
    let mut parts = Parts::default();
    parts
        .default_content_type("XML", "application/xml")
        .unwrap();
    parts
        .default_content_type("bin", "application/octet-stream")
        .unwrap();
    parts.put("book.xml", b"<doc/>".to_vec()).unwrap();
    parts.put("unused.bin", vec![9]).unwrap();
    parts
        .rel("", "root", "urn:document", "book.xml#section")
        .unwrap();
    let mut bytes = vec![];
    parts.finish(&mut bytes).unwrap();
    let mut package = open(&bytes).unwrap();
    assert_eq!(package.default_content_types().count(), 3);
    assert_eq!(package.content_type_overrides().count(), 0);
    let rel = &package.relationships("")[0];
    assert_eq!(
        (rel.target.as_str(), rel.fragment.as_deref()),
        ("book.xml", Some("section"))
    );
    let mut del = Parts::new();
    del.remove("book.xml").unwrap();
    let mut out = vec![];
    assert!(package.rewrite(del, &mut out).is_err());
    assert!(out.is_empty());
    let mut del = Parts::new();
    del.remove("unused.bin").unwrap();
    package.rewrite(del, &mut out).unwrap();
    let mut reopened = open(&out).unwrap();
    assert!(reopened.part("unused.bin").is_err());
    verify_unchanged(
        &mut package,
        &mut reopened,
        &BTreeSet::from(["unused.bin".into()]),
    )
    .unwrap();
}

const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
fn package() -> Vec<u8> {
    let mut p = Parts::new();
    p.rel(
        "",
        "doc",
        &format!("{OFFICE}/officeDocument"),
        "models/document.xml",
    )
    .unwrap();
    p.rel(
        "models/document.xml",
        "img",
        "urn:resource",
        "media/texture.bin",
    )
    .unwrap();
    p.external_rel(
        "models/document.xml",
        "site",
        "urn:link",
        "https://example.invalid/no-fetch",
    )
    .unwrap();
    p.content_type("models/document.xml", "application/xml")
        .unwrap();
    p.content_type("media/texture.bin", "application/octet-stream")
        .unwrap();
    p.put("models/document.xml",format!("<q:root xmlns:q='urn:model' xmlns:r='{OFFICE}' xmlns:x='urn:vendor' x:opaque='yes' r:embed='img'><x:extra/></q:root>").into_bytes()).unwrap();
    p.stream("media/texture.bin", |w| w.write_all(&[0, 1, 255, 0]))
        .unwrap();
    let mut out = vec![];
    p.finish(&mut out).unwrap();
    out
}
fn open(bytes: &[u8]) -> io::Result<Package<Cursor<&[u8]>>> {
    Package::open(Cursor::new(bytes), Limits::default())
}
#[test]
fn mixed_namespace_relationships_external_target_and_lossless_overlay() {
    let original = package();
    let mut pkg = open(&original).unwrap();
    let old_hash = pkg.digest();
    assert_eq!(
        pkg.relationships("models/document.xml")[0].target,
        "media/texture.bin"
    );
    assert!(pkg.relationships("models/document.xml")[1].external);
    let mut no_edit = vec![];
    pkg.rewrite(Parts::new(), &mut no_edit).unwrap();
    assert_eq!(no_edit, original);
    let mut delta = Parts::new();
    delta.put("media/texture.bin", vec![1, 2, 3]).unwrap();
    let mut out = vec![];
    pkg.rewrite(delta, &mut out).unwrap();
    let mut result = open(&out).unwrap();
    assert_ne!(result.digest(), old_hash);
    assert_eq!(result.bytes("media/texture.bin").unwrap(), [1, 2, 3]);
    verify_unchanged(
        &mut pkg,
        &mut result,
        &BTreeSet::from(["media/texture.bin".into()]),
    )
    .unwrap();
    assert!(verify_unchanged(&mut pkg, &mut result, &BTreeSet::new()).is_err());
    let mut delta = Parts::new();
    delta.put("media/extra.bin", vec![5]).unwrap();
    delta
        .content_type("media/extra.bin", "application/octet-stream")
        .unwrap();
    delta
        .rel(
            "models/document.xml",
            "other",
            "urn:extra",
            "media/extra.bin",
        )
        .unwrap();
    out.clear();
    pkg.rewrite(delta, &mut out).unwrap();
    let mut result = open(&out).unwrap();
    assert!(
        result
            .relationships("models/document.xml")
            .iter()
            .any(|r| r.id == "other")
    );
    verify_unchanged(
        &mut pkg,
        &mut result,
        &BTreeSet::from([
            "media/extra.bin".into(),
            "[Content_Types].xml".into(),
            "models/_rels/document.xml.rels".into(),
        ]),
    )
    .unwrap();
}
#[test]
fn refuses_invalid_graph_and_xml_before_publishing_any_bytes() {
    let raw = package();
    for doc in [
        "<root/><other/>",
        "<root>",
        "<bad:item/>",
        "<!DOCTYPE root><root/>",
        "<r:x xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships' r:id='missing'/>",
        "<root a='1' a='2'/>",
        "<relIds xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships' r:dm='missing'/>",
    ] {
        let mut p = open(&raw).unwrap();
        let mut edits = Parts::new();
        edits
            .put("models/document.xml", doc.as_bytes().to_vec())
            .unwrap();
        let mut out = vec![];
        assert!(p.rewrite(edits, &mut out).is_err(), "{doc}");
        assert!(out.is_empty());
    }
    for target in ["../escape", "/absolute", "dir\\a", "%2E%2e/item", "a//b"] {
        let mut p = Parts::default();
        assert!(p.put(target, vec![0]).is_err(), "{target}");
    }
    let mut p = open(&raw).unwrap();
    let mut d = Parts::new();
    d.rel("models/document.xml", "z", "urn:m", "absent.bin")
        .unwrap();
    assert!(p.rewrite(d, io::sink()).is_err());
    let mut d = Parts::new();
    d.put("models/_rels/document.xml.rels",br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r" Type="urn:a" Target="../../absent"/></Relationships>"#.to_vec()).unwrap();
    assert!(p.rewrite(d, io::sink()).is_err());
}
#[test]
fn expansion_depth_directory_and_source_snapshot_are_bounded() {
    let raw = package();
    for limits in [
        Limits {
            max_xml_depth: 1,
            ..Limits::default()
        },
        Limits {
            max_parts: 2,
            ..Limits::default()
        },
        Limits {
            max_directory_bytes: 45,
            ..Limits::default()
        },
        Limits {
            max_part_bytes: 3,
            ..Limits::default()
        },
        Limits {
            max_expanded_bytes: 20,
            ..Limits::default()
        },
        Limits {
            max_archive_bytes: 6,
            ..Limits::default()
        },
    ] {
        assert!(Package::open(Cursor::new(&raw), limits).is_err());
    }
    let mut zip = Parts::new();
    zip.put("data.bin", vec![0; 10000]).unwrap();
    zip.content_type("data.bin", "application/octet-stream")
        .unwrap();
    zip.rel("", "data", "urn:data", "data.bin").unwrap();
    let mut repetitive = vec![];
    zip.finish(&mut repetitive).unwrap();
    assert!(
        Package::open(
            Cursor::new(repetitive),
            Limits {
                max_expansion_ratio: 8,
                ..Limits::default()
            }
        )
        .is_err()
    );
    for bad in [&b"not a PK file"[..], &raw[..raw.len() - 9]] {
        assert!(open(bad).is_err());
    }
    let mut source = tempfile::NamedTempFile::new().unwrap();
    source.write_all(&raw).unwrap();
    source.flush().unwrap();
    let mut snap = Package::open(source.reopen().unwrap(), Limits::default()).unwrap();
    source.as_file_mut().set_len(0).unwrap();
    let mut restored = vec![];
    snap.copy_original(&mut restored).unwrap();
    assert_eq!(restored, raw);
    let mut chunk = [0; 2];
    snap.part("media/texture.bin")
        .unwrap()
        .read_exact(&mut chunk)
        .unwrap();
    assert_eq!(chunk, [0, 1]);
}

#[test]
fn utf16_metadata_keeps_namespace_attributes_when_extending_relationships() {
    const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    let raw = package();
    let mut pkg = open(&raw).unwrap();
    let rel_name = "models/_rels/document.xml.rels";
    let w = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?><p:Relationships xmlns:p="{REL}" xmlns:vendor="urn:extra" vendor:note="原样"><p:Relationship Id="img" Type="urn:resource" Target="../media/texture.bin"/></p:Relationships>"#
    );
    let mut encoded = vec![0xfe, 0xff];
    for unit in w.encode_utf16() {
        encoded.extend(unit.to_be_bytes())
    }
    let mut edits = Parts::new();
    edits.put(rel_name, encoded).unwrap();
    let mut wide = vec![];
    pkg.rewrite(edits, &mut wide).unwrap();
    let mut pkg = open(&wide).unwrap();
    let mut delta = Parts::new();
    delta
        .external_rel(
            "models/document.xml",
            "test",
            "urn:link",
            "https://example.invalid/离线",
        )
        .unwrap();
    let mut updated = vec![];
    pkg.rewrite(delta, &mut updated).unwrap();
    let mut result = open(&updated).unwrap();
    assert!(result.bytes(rel_name).unwrap().starts_with(&[0xfe, 0xff]));
    let mut decoded = String::new();
    result
        .xml_part(rel_name)
        .unwrap()
        .read_to_string(&mut decoded)
        .unwrap();
    assert!(decoded.contains("vendor:note=\"原样\""));
    assert_eq!(result.relationships("models/document.xml").len(), 2);
    verify_unchanged(
        &mut pkg,
        &mut result,
        &BTreeSet::from([rel_name.to_string()]),
    )
    .unwrap();
}
