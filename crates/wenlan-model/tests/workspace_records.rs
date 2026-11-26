use std::io::{self, Cursor, Read, Write};
use wenlan_model::base::Base;
use wenlan_model::board::Board;
use wenlan_model::deck::Deck;
use wenlan_model::document::{Block, BlockContent, Document, Image};
use wenlan_model::drawing::ColorToken;
use wenlan_model::files::{FileFormat, FileMetadata, FormatDetails, TextFormat};
use wenlan_model::id::*;
use wenlan_model::sheet::{AxisRun, CellInput, Sheet, Workbook};
use wenlan_model::workspace::{Asset, Page, PageContent, Workspace};
use wenlan_model::{Validate, decode, encode, read_record};

fn doc_id(n: u128) -> DocumentId {
    DocumentId::from_u128(n).unwrap()
}
fn block(n: u128) -> BlockId {
    BlockId::from_u128(n).unwrap()
}

fn project() -> Workspace {
    let mut ws = Workspace::new(WorkspaceId::from_u128(1).unwrap());
    ws.revision = 20;
    let asset = AssetId::from_u128(70).unwrap();
    let source = FileId::from_u128(71).unwrap();
    ws.assets.push(Asset {
        id: asset,
        media_type: "image/png".into(),
        byte_length: 1024,
        sha256: [42; 32],
    });
    ws.files.push(FileMetadata {
        id: source,
        path: r"C:\资料\纪要.md".into(),
        format: FileFormat::Md,
        observed: None,
        details: FormatDetails::Markdown(TextFormat::default()),
    });
    let doc = Document {
        blocks: vec![
            Block {
                id: block(40),
                parent: None,
                content: BlockContent::Source("汉😀\0\r\n正文\n".into()),
            },
            Block {
                id: block(41),
                parent: Some(block(40)),
                content: BlockContent::ChildPage(doc_id(11)),
            },
            Block {
                id: block(42),
                parent: None,
                content: BlockContent::Image(Image {
                    asset,
                    alt: "会议白板".into(),
                }),
            },
        ],
    };
    let mut sheet = Sheet::new(
        SheetId::from_u128(50).unwrap(),
        "预算",
        AxisRunId::from_u128(51).unwrap(),
        AxisRunId::from_u128(52).unwrap(),
    )
    .unwrap();
    sheet
        .set(
            "XFD1048576".parse().unwrap(),
            Some(CellInput::Number(7200.0)),
        )
        .unwrap();
    let contents = [
        PageContent::Document(doc),
        PageContent::Spreadsheet(Workbook::new(sheet)),
        PageContent::Database(Base::new(
            FieldId::from_u128(60).unwrap(),
            ViewId::from_u128(61).unwrap(),
        )),
        PageContent::Presentation(Deck::default()),
        PageContent::Board(Board::default()),
    ];
    for (offset, content) in contents.into_iter().enumerate() {
        let mut page = Page::new(
            doc_id(10 + offset as u128),
            format!("文稿 {offset}"),
            content,
            17,
        );
        if offset > 0 {
            page.parent = Some(doc_id(10));
        } else {
            page.source = Some(source);
        }
        ws.pages.push(page);
    }
    ws.active = Some(doc_id(11));
    ws.collapsed = vec![doc_id(12)];
    ws
}

struct ChunkWriter(Vec<u8>);
impl Write for ChunkWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = bytes.len().min(3);
        self.0.extend_from_slice(&bytes[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
struct ChunkReader<R>(R);
impl<R: Read> Read for ChunkReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(2);
        self.0.read(&mut buf[..n])
    }
}

#[test]
fn all_five_models_share_a_workspace_and_round_trip_via_partial_io() {
    let ws = project();
    let tokens = [
        ColorToken::WorkspaceDocument,
        ColorToken::WorkspaceSheet,
        ColorToken::WorkspaceBase,
        ColorToken::WorkspaceDeck,
        ColorToken::Whiteboard,
    ];
    assert!(ws.pages.iter().map(|p| p.content.color_token()).eq(tokens));
    let mut out = ChunkWriter(vec![]);
    encode(&ws, &mut out).unwrap();
    assert!(
        out.0.len() < 4096,
        "an almost empty million-row sheet must remain sparse"
    );
    assert_eq!(
        decode::<Workspace>(ChunkReader(out.0.as_slice())).unwrap(),
        ws
    );
}

#[test]
fn movement_keeps_ids_and_failure_preserves_existing_order_and_parent() {
    let mut ws = project();
    let before = ws.clone();
    assert!(ws.move_page(doc_id(10), Some(doc_id(11))).is_err());
    assert_eq!(ws, before);
    assert!(ws.move_page(doc_id(11), Some(doc_id(999))).is_err());
    assert_eq!(ws, before);
    ws.move_page(doc_id(11), Some(doc_id(12))).unwrap();
    assert_eq!(ws.pages[1].parent, Some(doc_id(12)));
    ws.validate().unwrap();
    ws.pages[2].deleted_at = Some(19);
    assert!(
        ws.validate().is_err(),
        "active sheet has a removed ancestor"
    );
    ws.active = Some(doc_id(10));
    ws.validate().unwrap(); // References survive soft deletion.
}

#[test]
fn foreign_keys_and_global_identity_are_validated_on_the_public_encode_path() {
    let reject = |ws: &Workspace| {
        let mut out = Vec::new();
        assert!(encode(ws, &mut out).is_err());
        assert!(
            out.is_empty(),
            "failed domain validation wrote part of a record"
        );
    };
    let mut ws = project();
    ws.assets.clear();
    reject(&ws);
    let mut ws = project();
    ws.files.clear();
    reject(&ws);
    let mut ws = project();
    ws.pages[1].id = doc_id(99);
    ws.active = None;
    reject(&ws); // A child-page link still refers to the old id.
    let mut ws = project();
    ws.collapsed.push(ws.collapsed[0]);
    reject(&ws);
    let mut ws = project();
    let PageContent::Spreadsheet(workbook) = &mut ws.pages[1].content else {
        unreachable!()
    };
    // Even a detached axis run cannot take an already-owned block identity.
    workbook.sheets[0].rows.runs.push(AxisRun {
        id: AxisRunId::from_u128(40).unwrap(),
        length: 1,
    });
    reject(&ws);
}

#[test]
fn version_one_id_has_a_stable_binary_representation_and_type_discriminator() {
    let id = doc_id(1);
    assert_eq!(std::mem::size_of::<DocumentId>(), 16);
    assert_eq!(id.to_bytes(), 1_u128.to_be_bytes());
    assert!(DocumentId::from_bytes([0; 16]).is_err());
    let mut expected = b"WLMF\x01\x00\x66\x00\x10\x00\x00\x00\x00\x00\x00\x00".to_vec();
    expected.extend_from_slice(&1_u128.to_be_bytes());
    expected.extend_from_slice(&[0xc0, 0x9e, 0x97, 0xfd]);
    let mut buf = Vec::new();
    encode(&id, &mut buf).unwrap();
    assert_eq!(buf, expected);
    assert_eq!(decode::<DocumentId>(&expected[..]).unwrap(), id);
    assert!(decode::<BlockId>(&expected[..]).is_err());
}

#[test]
fn sequential_records_honor_byte_budgets_and_standalone_decode_requires_eof() {
    let mut buf = Vec::new();
    encode(&doc_id(11), &mut buf).unwrap();
    encode(&block(12), &mut buf).unwrap();
    let mut r = Cursor::new(&buf);
    assert_eq!(read_record::<DocumentId>(&mut r, 16).unwrap(), doc_id(11));
    assert_eq!(read_record::<BlockId>(&mut r, 16).unwrap(), block(12));
    assert_eq!(r.position(), buf.len() as u64);
    assert!(read_record::<DocumentId>(&buf[..], 15).is_err());
    assert!(decode::<DocumentId>(&buf[..]).is_err());
}

#[test]
fn bad_magic_version_payload_checksum_and_all_truncations_are_rejected() {
    let mut valid = Vec::new();
    encode(&doc_id(12), &mut valid).unwrap();
    for end in 0..valid.len() {
        assert!(decode::<DocumentId>(&valid[..end]).is_err());
    }
    for index in [0, 4, 6, 8, 16, valid.len() - 1] {
        let mut damaged = valid.clone();
        damaged[index] ^= 1;
        assert_eq!(
            decode::<DocumentId>(&damaged[..]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
}

#[test]
fn very_deep_tree_validates_iteratively_and_detects_a_back_edge() {
    let mut ws = Workspace::new(WorkspaceId::from_u128(1).unwrap());
    // Reverse order forces traversal of the whole ancestor chain in a single pass.
    for n in 2..12_002 {
        let mut p = Page::new(doc_id(n), "", PageContent::Document(Document::default()), 0);
        p.parent = (n < 12_001).then(|| doc_id(n + 1));
        ws.pages.push(p);
    }
    ws.validate().unwrap();
    ws.pages.last_mut().unwrap().parent = Some(doc_id(2));
    assert!(ws.validate().is_err());
}
