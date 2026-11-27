use super::{
    flow::{Cached, Cursor, Fields},
    paint::Typesetter,
    *,
};
use crate::shaping::{FontBook, Shaper};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default)]
pub struct LayoutStats {
    pub passes: usize,
    pub pages_composed: usize,
    pub pages_reused: usize,
    /// First physical page actually typeset, 1-based. None when the cache remained valid.
    pub first_composed: Option<usize>,
}
pub struct PagePreview {
    pub page: Arc<LaidPage>,
    pub revision: u64,
}
pub struct Paginated {
    pub pages: Vec<Arc<LaidPage>>,
    pub revision: u64,
    pub stats: LayoutStats,
}
pub struct Paginator {
    shaper: Shaper,
    previous: Option<Arc<WordDocument>>,
    cache: Vec<Cached>,
    fields: Fields,
    pub max_passes: usize,
    pub max_pages: usize,
}
impl Default for Paginator {
    fn default() -> Self {
        Self::new(Shaper::new())
    }
}
type Key = (usize, usize);
enum Changes {
    None,
    All,
    Edited {
        span: Option<(Key, Key)>,
        notes: BTreeSet<wenlan_model::id::BlockId>,
    },
}
impl Changes {
    fn between(a: &WordDocument, b: &WordDocument) -> Self {
        if a.id != b.id || a.view != b.view || a.sections.len() != b.sections.len() {
            return Self::All;
        }
        let notes = a
            .notes
            .keys()
            .chain(b.notes.keys())
            .filter(|k| a.notes.get(k) != b.notes.get(k))
            .copied()
            .collect::<BTreeSet<_>>();
        let mut changed = None;
        for (s, (left, right)) in a.sections.iter().zip(&b.sections).enumerate() {
            if left.start != right.start || left.page != right.page {
                // A successor can inherit this section's bands.
                let begin = changed.map_or((s, 0), |(first, _)| first);
                changed = Some((begin, (usize::MAX, usize::MAX)));
                break;
            }
            for i in 0..left.blocks.len().max(right.blocks.len()) {
                let refers = |b: &Block| matches!(b,Block::Paragraph(p) if p.spans.iter().any(|span|matches!(span,Span::Note(k) if notes.contains(k))));
                if left.blocks.get(i) != right.blocks.get(i)
                    || (!notes.is_empty() && right.blocks.get(i).is_some_and(refers))
                {
                    let first = changed.get_or_insert(((s, i), (s, i)));
                    first.1 = (s, i);
                }
            }
        }
        if changed.is_none() && notes.is_empty() {
            Self::None
        } else {
            Self::Edited {
                span: changed,
                notes,
            }
        }
    }
    fn can_reuse(&self, p: &Cached) -> bool {
        match self {
            Self::None => true,
            Self::All => false,
            Self::Edited { span, notes } => {
                span.is_none_or(|(a, b)| p.through < a || (p.start.section, p.start.block) > b)
                    && (notes.is_empty()
                        || !p.page.placements.iter().any(|v| {
                            matches!(v.role, Role::Footnote | Role::Endnote)
                                && v.block.is_some_and(|k| notes.contains(&k))
                        }))
            }
        }
    }
}
impl Paginator {
    pub fn new(shaper: Shaper) -> Self {
        Self {
            shaper,
            previous: None,
            cache: vec![],
            fields: Fields::default(),
            max_passes: 16,
            max_pages: 100_000,
        }
    }
    pub fn fonts(&self) -> &FontBook {
        self.shaper.fonts()
    }
    pub fn shaper_mut(&mut self) -> &mut Shaper {
        self.cache.clear();
        self.previous = None;
        &mut self.shaper
    }
    fn initial_fields(&self, doc: &WordDocument) -> Fields {
        if self
            .previous
            .as_ref()
            .is_some_and(|old| old.id == doc.id && old.view == doc.view)
        {
            self.fields.clone()
        } else {
            Fields::default()
        }
    }
    /// The first page can be shown before global field values have converged.
    /// Preview and settled output use distinct types.
    pub fn preview(&mut self, doc: &WordDocument) -> io::Result<PagePreview> {
        doc.validate()?;
        let fields = self.initial_fields(doc);
        let mut types = Typesetter::new(&mut self.shaper);
        let page = super::flow::page(doc, &mut types, &fields, &Cursor::default(), 1)?.page;
        Ok(PagePreview {
            page,
            revision: doc.revision,
        })
    }
    /// Publish only when every used field agrees with all laid-out destinations.
    /// A failed or cyclic revision leaves the previous complete layout untouched.
    pub fn paginate(&mut self, doc: Arc<WordDocument>) -> io::Result<Paginated> {
        doc.validate()?;
        let mut changes = self
            .previous
            .as_ref()
            .map_or(Changes::All, |old| Changes::between(old, &doc));
        let mut baseline = std::borrow::Cow::Borrowed(self.cache.as_slice());
        let mut fields = self.initial_fields(&doc);
        let mut seen = BTreeSet::new();
        let mut stats = LayoutStats::default();
        let mut types = Typesetter::new(&mut self.shaper);
        for _ in 0..self.max_passes {
            if !seen.insert(fields.clone()) {
                return Err(bad("page field layout oscillates"));
            }
            stats.passes += 1;
            let mut pages = vec![];
            let mut c = Cursor::default();
            let mut next = Fields::default();
            while !c.done {
                let i = pages.len();
                if i >= self.max_pages {
                    return Err(bad("page limit exceeded"));
                }
                let entry = if let Some(prior) = baseline
                    .get(i)
                    .filter(|p| p.start == c && changes.can_reuse(p) && p.field_valid(&fields))
                {
                    stats.pages_reused += 1;
                    prior.clone()
                } else {
                    stats.pages_composed += 1;
                    stats.first_composed.get_or_insert(i + 1);
                    super::flow::page(&doc, &mut types, &fields, &c, i + 1)?
                };
                for (key, text) in &entry.bookmarks {
                    next.bookmarks.insert(key.clone(), (i + 1, text.clone()));
                }
                for (level, title) in &entry.headings {
                    next.headings.push((*level, title.clone(), i + 1))
                }
                c = entry.end.clone();
                pages.push(entry);
            }
            next.total = pages.len();
            if pages.iter().all(|p| p.field_valid(&next)) {
                let result = Paginated {
                    revision: doc.revision,
                    pages: pages.iter().map(|p| p.page.clone()).collect(),
                    stats,
                };
                self.previous = Some(doc);
                self.fields = next;
                self.cache = pages;
                return Ok(result);
            }
            changes = Changes::None;
            fields = next;
            baseline = std::borrow::Cow::Owned(pages);
        }
        Err(bad("page field iteration limit exceeded"))
    }
}
