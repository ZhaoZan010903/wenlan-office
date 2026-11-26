//! Workspace document blocks in reading order. Parentage uses stable IDs.
use crate::drawing::Paint;
use crate::id::{AssetId, BlockId, DocumentId};
use crate::{ModelError, Validate, validate_forest};

/// Formatting applies to this run only. Omitted properties inherit the surrounding style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub font: Option<String>,
    pub size_millipoints: Option<u32>,
    pub foreground: Option<Paint>,
    pub link: Option<String>,
}
wire_struct!(TextRun {
    text,
    bold,
    italic,
    underline,
    font,
    size_millipoints,
    foreground,
    link
});

impl Validate for TextRun {
    fn validate(&self) -> Result<(), ModelError> {
        if self.size_millipoints == Some(0) {
            return Err(ModelError::new("font size must be positive"));
        }
        if self.font.as_deref().is_some_and(|s| s.trim().is_empty()) {
            return Err(ModelError::new("font family cannot be blank"));
        }
        if self.link.as_deref().is_some_and(|s| s.trim().is_empty()) {
            return Err(ModelError::new("link cannot be blank"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub level: u8,
    pub runs: Vec<TextRun>,
}
wire_struct!(Heading { level, runs });

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub checked: bool,
    pub runs: Vec<TextRun>,
}
wire_struct!(Task { checked, runs });

#[derive(Clone, Debug, PartialEq)]
pub struct CodeBlock {
    pub language: String,
    pub source: String,
}
wire_struct!(CodeBlock { language, source });

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub asset: AssetId,
    pub alt: String,
}
wire_struct!(Image { asset, alt });

#[derive(Clone, Debug, PartialEq)]
pub enum BlockContent {
    Paragraph(Vec<TextRun>),
    Heading(Heading),
    Quote(Vec<TextRun>),
    Bullet(Vec<TextRun>),
    Numbered(Vec<TextRun>),
    Task(Task),
    Code(CodeBlock),
    Image(Image),
    ChildPage(DocumentId),
    /// Original source for extension blocks the current editor cannot project.
    Source(String),
}
wire_variants!(BlockContent {
    Paragraph(Vec<TextRun>)=0, Heading(Heading)=1, Quote(Vec<TextRun>)=2,
    Bullet(Vec<TextRun>)=3, Numbered(Vec<TextRun>)=4, Task(Task)=5,
    Code(CodeBlock)=6, Image(Image)=7, ChildPage(DocumentId)=8, Source(String)=9
});

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub id: BlockId,
    pub parent: Option<BlockId>,
    pub content: BlockContent,
}
wire_struct!(Block {
    id,
    parent,
    content
});

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    /// Sibling order is their relative order in this vector.
    pub blocks: Vec<Block>,
}
wire_struct!(Document { blocks });

impl Document {
    pub(crate) fn asset_links(&self) -> impl Iterator<Item = AssetId> + '_ {
        self.blocks.iter().filter_map(|block| match &block.content {
            BlockContent::Image(image) => Some(image.asset),
            _ => None,
        })
    }

    pub(crate) fn page_links(&self) -> impl Iterator<Item = DocumentId> + '_ {
        self.blocks.iter().filter_map(|block| match &block.content {
            BlockContent::ChildPage(target) => Some(*target),
            _ => None,
        })
    }

    pub(crate) fn entity_ids(&self) -> Vec<u128> {
        self.blocks.iter().map(|b| b.id.get()).collect()
    }
}

impl Validate for Document {
    fn validate(&self) -> Result<(), ModelError> {
        validate_forest(self.blocks.iter().map(|b| (b.id, b.parent)))?;
        for block in &self.blocks {
            let runs = match &block.content {
                BlockContent::Heading(heading) => {
                    if !(1..=6).contains(&heading.level) {
                        return Err(ModelError::new("heading level must be 1 through 6"));
                    }
                    &heading.runs
                }
                BlockContent::Task(task) => &task.runs,
                BlockContent::Paragraph(runs)
                | BlockContent::Quote(runs)
                | BlockContent::Bullet(runs)
                | BlockContent::Numbered(runs) => runs,
                _ => continue,
            };
            for run in runs {
                run.validate()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode, encode};
    fn id(n: u128) -> BlockId {
        BlockId::from_u128(n).unwrap()
    }

    #[test]
    fn reordering_preserves_parents_and_page_links() {
        let other = DocumentId::from_u128(100).unwrap();
        let doc = Document {
            blocks: vec![
                Block {
                    id: id(2),
                    parent: Some(id(1)),
                    content: BlockContent::ChildPage(other),
                },
                Block {
                    id: id(1),
                    parent: None,
                    content: BlockContent::Heading(Heading {
                        level: 2,
                        runs: vec![TextRun {
                            text: "归档📚".into(),
                            bold: true,
                            ..Default::default()
                        }],
                    }),
                },
            ],
        };
        let mut bytes = Vec::new();
        encode(&doc, &mut bytes).unwrap();
        let back: Document = decode(bytes.as_slice()).unwrap();
        assert_eq!(back, doc);
        assert_eq!(back.page_links().collect::<Vec<_>>(), [other]);
    }

    #[test]
    fn invalid_hierarchy_and_heading_rejected_before_encoding() {
        let mut doc = Document {
            blocks: vec![
                Block {
                    id: id(1),
                    parent: Some(id(2)),
                    content: BlockContent::Paragraph(vec![]),
                },
                Block {
                    id: id(2),
                    parent: Some(id(1)),
                    content: BlockContent::Paragraph(vec![]),
                },
            ],
        };
        assert!(encode(&doc, Vec::new()).is_err());
        doc.blocks[1].parent = None;
        doc.blocks[0].parent = Some(id(4));
        assert!(doc.validate().is_err());
        doc.blocks[0].parent = None;
        doc.blocks[0].content = BlockContent::Heading(Heading {
            level: 7,
            runs: vec![],
        });
        assert!(doc.validate().is_err());
    }
}
