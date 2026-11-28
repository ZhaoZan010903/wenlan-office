use super::*;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use wenlan_app::local::{SourceLocation, SourceMatch};
use wenlan_model::files::FileClass;
use writing::WritingSnapshot;

pub(super) type BackupKey = (FileId, [u8; 32]);
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum FolderPlace {
    Quick(&'static str),
    Drive(PathBuf),
    Favorite,
    Picked,
}

#[derive(Default)]
pub(super) struct CenterState {
    pub(super) filter: usize,
    pub(super) query: String,
    pub(super) folder_query: String,
    pub(super) place: Option<FolderPlace>,
    pub(super) pins: BTreeSet<PathBuf>,
    pub(super) tiles: bool,
    pub(super) settings: usize,
    pub(super) history: Option<PathBuf>,
    pub(super) integrity: std::collections::BTreeMap<BackupKey, bool>,
    verification: Option<Arc<AtomicBool>>,
    preview_request: u64,
    pub(super) hits: Vec<SourceHit>,
    pub(super) searching: bool,
    worker: Option<Arc<AtomicBool>>,
    pending: Option<SourceHit>,
}

#[derive(Clone, Debug)]
pub(super) struct SourceHit {
    target: SearchTarget,
    pub found: Option<SourceMatch>,
}
#[derive(Clone, Debug)]
enum SearchTarget {
    File(PathBuf),
    Untitled(TabId, String),
}
impl SourceHit {
    pub(super) fn name_path(&self) -> &Path {
        match &self.target {
            SearchTarget::File(path) => path,
            SearchTarget::Untitled(_, title) => Path::new(title),
        }
    }
}
fn search_snapshot(
    snapshot: &WritingSnapshot,
    query: &str,
    cancel: &AtomicBool,
) -> Option<SourceMatch> {
    match snapshot {
        WritingSnapshot::Markdown { source, .. } => SourceMatch::in_markdown(source, query),
        WritingSnapshot::Text(doc) => SourceMatch::in_text(doc, query, cancel).ok().flatten(),
    }
}

#[derive(Clone, Debug)]
pub(super) enum Action {
    Filter(usize),
    Query(String),
    FolderQuery(String),
    BrowseDrive(PathBuf),
    BrowseFolder,
    Layout(bool),
    Settings(usize),
    Pin(PathBuf),
    History(PathBuf),
    AllBackups,
    Verified(Arc<AtomicBool>, Vec<(BackupKey, bool)>),
    Preview(FileId, [u8; 32], PathBuf),
    PreviewReady(u64, String, String),
    AskPurge(String),
    Hits(Arc<AtomicBool>, Vec<SourceHit>),
    Go(SourceHit),
}
pub(super) const FILTERS: [&str; 6] = ["全部", "Word", "Excel", "PPT", "PDF", "Markdown · TXT"];
pub(super) const SETTINGS: [&str; 4] = ["常规与外观", "编辑器偏好", "保存与备份", "快捷键与关于"];

impl CenterState {
    pub(super) fn reset_search(&mut self) {
        if let Some(previous) = self.worker.take() {
            previous.store(true, Ordering::Release)
        }
        self.hits.clear();
        self.searching = false;
        self.pending = None;
    }
    pub(super) fn visible<'a>(
        &self,
        rows: &'a [DirectoryRow],
        folder: bool,
    ) -> Vec<&'a DirectoryRow> {
        let needle = if folder {
            &self.folder_query
        } else {
            &self.query
        }
        .trim()
        .to_lowercase();
        let mut result: Vec<_> = rows
            .iter()
            .filter(|f| {
                if folder {
                    return needle.is_empty()
                        || f.path
                            .file_name()
                            .is_some_and(|v| v.to_string_lossy().to_lowercase().contains(&needle));
                }
                let class = f
                    .path
                    .extension()
                    .and_then(|e| e.to_str())
                    .and_then(FileFormat::from_extension)
                    .map(FileFormat::class);
                let kind = match class {
                    Some(FileClass::Word) => 1,
                    Some(FileClass::Spreadsheet) => 2,
                    Some(FileClass::Presentation) => 3,
                    Some(FileClass::Pdf) => 4,
                    Some(FileClass::Markdown | FileClass::Text) => 5,
                    None => 0,
                };
                (self.filter == 0 || self.filter == kind)
                    && (needle.is_empty()
                        || f.path.to_string_lossy().to_lowercase().contains(&needle))
            })
            .collect();
        result.sort_by_key(|f| !self.pins.contains(&f.path));
        result
    }
}
impl Shell {
    pub(super) fn center_action(&mut self, action: Action) -> Result<Task<Msg>> {
        match action {
            Action::Filter(v) => self.center_state.filter = v,
            Action::Query(v) => self.center_state.query = v,
            Action::FolderQuery(v) => self.center_state.folder_query = v,
            Action::BrowseDrive(path) => {
                return self.browse_place(&path, FolderPlace::Drive(path.clone()));
            }
            Action::BrowseFolder => {
                return self.pick_path(wenlan_app::local::DialogKind::Directory, |shell, path| {
                    shell.browse_place(&path, FolderPlace::Picked)
                });
            }
            Action::Layout(v) => self.center_state.tiles = v,
            Action::Settings(v) => self.center_state.settings = v,
            Action::Pin(path) => {
                self.db()?.toggle_pin(&path)?;
                self.refresh()?;
            }
            Action::History(path) => {
                let task = self.action(Act::Nav(Nav::Backups))?;
                self.center_state.history = Some(path);
                return Ok(task);
            }
            Action::Verified(run, rows) => {
                if self
                    .center_state
                    .verification
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &run))
                {
                    self.center_state.integrity = rows.into_iter().collect();
                    self.center_state.verification = None;
                }
            }
            Action::AllBackups => self.center_state.history = None,
            Action::PreviewReady(request, title, detail) => {
                if self.active == 0
                    && self.nav == Nav::Backups
                    && self.modal.is_none()
                    && self.center_state.preview_request == request
                {
                    return self.show_modal(Modal::Info { title, detail });
                }
            }
            Action::Preview(id, sha, path) => {
                self.center_state.preview_request =
                    self.center_state.preview_request.wrapping_add(1);
                let request = self.center_state.preview_request;
                let profile = self.profile.clone();
                return Ok(Task::perform(
                    async move {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        let preview = Local::worker(&profile)
                            .and_then(|db| db.preview_backup(id, sha, &path));
                        match preview {
                            Ok(p) => (
                                format!("只读预览 · {name}"),
                                format!("校验完整    {} 字节\n\n{}", p.bytes, p.text),
                            ),
                            Err(e) => ("无法预览这个版本".into(), e.to_string()),
                        }
                    },
                    move |(title, detail)| {
                        Msg::Center(Action::PreviewReady(request, title, detail))
                    },
                ));
            }
            Action::AskPurge(key) => {
                return self.show_modal(Modal::Confirm {
                    title: "彻底删除这个项目？".into(),
                    detail: "此操作无法撤销。".into(),
                    action: Confirm::Purge(key),
                });
            }
            Action::Hits(token, hits) => {
                if self
                    .center_state
                    .worker
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(active, &token))
                    && matches!(self.modal, Some(Modal::Search { .. }))
                {
                    self.center_state.worker = None;
                    self.center_state.hits = hits;
                    self.center_state.searching = false;
                }
            }
            Action::Go(hit) => {
                self.modal = None;
                let open = match &hit.target {
                    SearchTarget::File(path) => self.open_file(path.clone(), None)?,
                    SearchTarget::Untitled(id, _) if self.index(*id).is_some() => {
                        self.select(*id)?
                    }
                    SearchTarget::Untitled(..) => return Ok(Task::none()),
                };
                self.center_state.pending = Some(hit);
                return Ok(Task::batch([open, self.finish_source_jump()?]));
            }
        }
        Ok(Task::none())
    }
    pub(super) fn verify_history(&mut self) -> Task<Msg> {
        self.center_state.preview_request = self.center_state.preview_request.wrapping_add(1);
        if let Some(old) = self.center_state.verification.take() {
            old.store(true, Ordering::Release)
        }
        self.center_state.integrity.clear();
        if self.nav != Nav::Backups || self.backups.is_empty() {
            return Task::none();
        }
        let run = Arc::new(AtomicBool::new(false));
        self.center_state.verification = Some(run.clone());
        let versions: Vec<_> = self.backups.iter().map(|b| (b.id, b.digest)).collect();
        let profile = self.profile.clone();
        Task::perform(
            async move {
                let mut result = Vec::new();
                if let Ok(local) = Local::worker(&profile) {
                    for (id, digest) in versions {
                        if run.load(Ordering::Acquire) {
                            break;
                        }
                        result.push(((id, digest), local.verify_backup(id, digest).is_ok()));
                    }
                }
                (run, result)
            },
            |(run, rows)| Msg::Center(Action::Verified(run, rows)),
        )
    }
    pub(super) fn browse_place(&mut self, path: &Path, place: FolderPlace) -> Result<Task<Msg>> {
        if place == FolderPlace::Favorite {
            self.db()?.select_root(path)?;
        } else {
            self.db()?.browse_root(path)?;
        }
        self.relative.clear();
        self.center_state.folder_query.clear();
        self.center_state.place = Some(place);
        self.interactions.selected = None;
        self.nav = Nav::Folder;
        self.refresh()?;
        self.select(0)
    }
    pub(super) fn begin_source_search(&mut self, q: String) -> Task<Msg> {
        let state = &mut self.center_state;
        state.reset_search();
        if q.trim().is_empty() {
            return Task::none();
        }
        let cancel = Arc::new(AtomicBool::new(false));
        state.worker = Some(cancel.clone());
        state.searching = true;
        let paths: BTreeSet<_> = self
            .recent
            .iter()
            .chain(&self.entries)
            .filter(|f| !f.directory)
            .map(|f| f.path.clone())
            .collect();
        let untitled: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|t| match (&t.origin, &t.body) {
                (Origin::Untitled { .. }, Body::Writing(w)) => {
                    Some((t.id, t.title.clone(), w.file_snapshot()))
                }
                _ => None,
            })
            .collect();
        let mut open: std::collections::BTreeMap<_, _> = self
            .tabs
            .iter()
            .filter_map(|tab| match (&tab.origin, &tab.body) {
                (Origin::Disk(binding), Body::Writing(w)) => {
                    Some((binding.file.path.clone(), w.file_snapshot()))
                }
                _ => None,
            })
            .collect();
        let profile = self.profile.clone();
        Task::perform(
            async move {
                let query = q.trim();
                let name_query = query.to_lowercase();
                let mut results = Vec::new();
                for (id, title, snapshot) in untitled {
                    if cancel.load(Ordering::Acquire) || results.len() >= 60 {
                        break;
                    }
                    let found = search_snapshot(&snapshot, query, &cancel);
                    if found.is_some() || title.to_lowercase().contains(&name_query) {
                        results.push(SourceHit {
                            target: SearchTarget::Untitled(id, title),
                            found,
                        });
                    }
                }
                if let Ok(db) = Local::worker(&profile) {
                    for path in paths {
                        if cancel.load(Ordering::Acquire) || results.len() >= 60 {
                            break;
                        }
                        let hit = match open.remove(&path) {
                            Some(snapshot) => search_snapshot(&snapshot, query, &cancel),
                            None => db.first_source_match(&path, query, &cancel).ok().flatten(),
                        };
                        if let Some(found) = hit {
                            results.push(SourceHit {
                                target: SearchTarget::File(path),
                                found: Some(found),
                            })
                        }
                    }
                }
                (cancel, results)
            },
            |(token, hits)| Msg::Center(Action::Hits(token, hits)),
        )
    }
    pub(super) fn finish_source_jump(&mut self) -> Result<Task<Msg>> {
        let Some(hit) = self.center_state.pending.as_ref() else {
            return Ok(Task::none());
        };
        let selected = match &hit.target {
            SearchTarget::File(path) => {
                matches!(&self.tab().origin, Origin::Disk(b) if &b.file.path == path)
            }
            SearchTarget::Untitled(id, _) => *id == self.active,
        };
        if !selected {
            return Ok(Task::none());
        }
        let Some(found) = self.center_state.pending.take().and_then(|hit| hit.found) else {
            self.focus(self.writer_present())?;
            return Ok(Task::none());
        };
        if let SourceLocation::Pdf(found) = found.location {
            return self.pdf_msg(self.active, PdfMessage::RevealText(found));
        }
        if let SourceLocation::Text(range) = found.location
            && let Some(w) = self.writer()
        {
            w.jump_hit_utf16(range)?;
            self.reframe()?;
            self.focus(true)?;
        }
        Ok(Task::none())
    }
}
