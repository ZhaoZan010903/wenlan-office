//! The ordered page list represents sibling order. Ownership by a parent is
//! separate from a child-page link in a document and from the disk source.
use crate::base::Base;
use crate::board::Board;
use crate::deck::Deck;
use crate::document::Document;
use crate::files::FileMetadata;
use crate::id::{AssetId, DocumentId, FileId, WorkspaceId};
use crate::links::{LocalLink, validate_links};
use crate::sheet::Workbook;
use crate::{ModelError, Validate, validate_forest};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq)]
pub enum PageContent {
    Document(Document),
    Spreadsheet(Workbook),
    Database(Base),
    Presentation(Deck),
    Board(Board),
}
wire_variants!(PageContent {
    Document(Document)=0, Spreadsheet(Workbook)=1, Database(Base)=2, Presentation(Deck)=3, Board(Board)=4,
});
impl PageContent {
    pub const fn color_token(&self) -> crate::drawing::ColorToken {
        use crate::drawing::ColorToken;
        match self {
            Self::Document(_) => ColorToken::WorkspaceDocument,
            Self::Spreadsheet(_) => ColorToken::WorkspaceSheet,
            Self::Database(_) => ColorToken::WorkspaceBase,
            Self::Presentation(_) => ColorToken::WorkspaceDeck,
            Self::Board(_) => ColorToken::Whiteboard,
        }
    }

    fn entity_ids(&self) -> Vec<u128> {
        match self {
            Self::Document(doc) => doc.entity_ids(),
            Self::Spreadsheet(book) => book.entity_ids(),
            Self::Database(base) => base.entity_ids(),
            Self::Presentation(deck) => deck.entity_ids(),
            Self::Board(board) => board.entity_ids(),
        }
    }
}
impl Validate for PageContent {
    fn validate(&self) -> Result<(), ModelError> {
        match self {
            Self::Document(doc) => doc.validate(),
            Self::Spreadsheet(book) => book.validate(),
            Self::Database(base) => base.validate(),
            Self::Presentation(deck) => deck.validate(),
            Self::Board(board) => board.validate(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub id: DocumentId,
    pub parent: Option<DocumentId>,
    pub title: String,
    pub favorite: bool,
    /// Unix milliseconds from the caller's clock.
    pub created_at: i64,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
    pub revision: u64,
    /// Optional source of an import. Several independent pages may originate in one file.
    pub source: Option<FileId>,
    pub content: PageContent,
}
wire_struct!(Page {
    id,
    parent,
    title,
    favorite,
    created_at,
    updated_at,
    deleted_at,
    revision,
    source,
    content
});

impl Page {
    pub fn new(id: DocumentId, title: impl Into<String>, content: PageContent, now: i64) -> Self {
        Self {
            id,
            title: title.into(),
            content,
            parent: None,
            favorite: false,
            created_at: now,
            updated_at: now,
            deleted_at: None,
            revision: 0,
            source: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub id: AssetId,
    pub media_type: String,
    pub byte_length: u64,
    pub sha256: [u8; 32],
}
wire_struct!(Asset {
    id,
    media_type,
    byte_length,
    sha256
});

#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub revision: u64,
    pub pages: Vec<Page>,
    pub active: Option<DocumentId>,
    pub collapsed: Vec<DocumentId>,
    pub files: Vec<FileMetadata>,
    pub assets: Vec<Asset>,
    pub links: Vec<LocalLink>,
}
wire_struct!(Workspace {
    id,
    revision,
    pages,
    active,
    collapsed,
    files,
    assets,
    links
});

impl Workspace {
    pub fn new(id: WorkspaceId) -> Self {
        Self {
            id,
            revision: 0,
            pages: Vec::new(),
            active: None,
            collapsed: Vec::new(),
            files: Vec::new(),
            assets: Vec::new(),
            links: Vec::new(),
        }
    }

    /// Changes ownership without changing the page or the anchors held by other documents.
    pub fn move_page(
        &mut self,
        id: DocumentId,
        parent: Option<DocumentId>,
    ) -> Result<(), ModelError> {
        let index = self
            .pages
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| ModelError::new("page to move is missing"))?;
        let pages: BTreeMap<_, _> = self.pages.iter().map(|p| (p.id, p)).collect();
        Self::check_visible(&pages, Some(id))?;
        Self::check_visible(&pages, parent)?;
        validate_forest(
            self.pages
                .iter()
                .map(|p| (p.id, if p.id == id { parent } else { p.parent })),
        )?;
        self.pages[index].parent = parent;
        Ok(())
    }

    fn check_visible(
        pages: &BTreeMap<DocumentId, &Page>,
        mut id: Option<DocumentId>,
    ) -> Result<(), ModelError> {
        let mut visited = BTreeSet::new();
        while let Some(current) = id {
            if !visited.insert(current) {
                return Err(ModelError::new("cyclic page ancestry"));
            }
            let page = pages
                .get(&current)
                .ok_or_else(|| ModelError::new("missing page"))?;
            if page.deleted_at.is_some() {
                return Err(ModelError::new("page is in the recycle bin"));
            }
            id = page.parent;
        }
        Ok(())
    }
}

impl Validate for Workspace {
    fn validate(&self) -> Result<(), ModelError> {
        validate_forest(self.pages.iter().map(|p| (p.id, p.parent)))?;
        let pages: BTreeMap<_, _> = self.pages.iter().map(|p| (p.id, p)).collect();
        Self::check_visible(&pages, self.active)?;
        let mut collapsed = BTreeSet::new();
        if self
            .collapsed
            .iter()
            .any(|id| !pages.contains_key(id) || !collapsed.insert(id))
        {
            return Err(ModelError::new("unknown or repeated collapsed page"));
        }

        let mut identities = BTreeSet::from([self.id.get()]);
        for link in &self.links {
            if !identities.insert(link.id.get()) {
                return Err(ModelError::new("duplicate link identity"));
            }
        }
        let mut assets = BTreeSet::new();
        let mut files = BTreeSet::new();
        for asset in &self.assets {
            if asset.media_type.trim().is_empty() || !identities.insert(asset.id.get()) {
                return Err(ModelError::new(
                    "invalid asset type or duplicate asset identity",
                ));
            }
            assets.insert(asset.id);
        }
        for file in &self.files {
            file.validate()?;
            if !identities.insert(file.id.get()) {
                return Err(ModelError::new("duplicate file identity"));
            }
            files.insert(file.id);
        }
        for page in &self.pages {
            if !identities.insert(page.id.get()) {
                return Err(ModelError::new("duplicate page identity"));
            }
            if page.source.is_some_and(|id| !files.contains(&id)) {
                return Err(ModelError::new("page source file is missing"));
            }
            page.content.validate()?;
            if page
                .content
                .entity_ids()
                .into_iter()
                .any(|id| !identities.insert(id))
            {
                return Err(ModelError::new(
                    "identity is already owned in this workspace",
                ));
            }
            match &page.content {
                PageContent::Document(doc) => {
                    if doc.page_links().any(|id| !pages.contains_key(&id)) {
                        return Err(ModelError::new("document links to a missing page"));
                    }
                    if doc.asset_links().any(|id| !assets.contains(&id)) {
                        return Err(ModelError::new("document image refers to a missing asset"));
                    }
                }
                PageContent::Presentation(deck)
                    if deck.asset_links().any(|id| !assets.contains(&id)) =>
                {
                    return Err(ModelError::new("presentation refers to a missing asset"));
                }
                _ => {}
            }
        }
        validate_links(&self.links, &pages)
    }
}
