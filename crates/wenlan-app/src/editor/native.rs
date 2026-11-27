//! A fresh TSF context addresses the visible text it first received. That
//! text may still contain an uncommitted draft restored from an earlier host.
use super::*;

#[derive(Clone, Debug)]
pub(super) struct NativeBase {
    span: Span,
    phase: InputPhase,
    prior: Option<Composition>,
    /// Only a recovered marked segment requires an alternate pre-transaction view.
    projected: Option<String>,
    selection: Range<usize>,
}
struct Replacement {
    range: Range<usize>,
    text: String,
    prefix: usize,
}
impl NativeBase {
    fn replacement_span(&self, range: Range<usize>) -> Span {
        if self.span.range() == range {
            self.span
        } else {
            span(range)
        }
    }
    fn capture(editor: &Editor, selection: Range<usize>) -> Self {
        let prior = editor.state.draft.clone();
        let projected = prior.as_ref().map(|_| editor.projection().0);
        Self {
            span: editor.state.span,
            phase: editor.phase(),
            prior,
            projected,
            selection,
        }
    }
    fn replacement(
        &self,
        committed: &str,
        selection: Range<usize>,
        text: &str,
    ) -> Option<Replacement> {
        if selection.start > selection.end {
            return None;
        }
        let shown = self.projected.as_deref().unwrap_or(committed);
        let a = byte_at(shown, selection.start)?;
        let b = byte_at(shown, selection.end)?;
        let a = floor(shown, a);
        let b = if selection.is_empty() {
            a
        } else {
            ceil(shown, b)
        };
        let Some(prior) = &self.prior else {
            return Some(Replacement {
                range: a..b,
                text: text.into(),
                prefix: 0,
            });
        };
        let original = self.span.range();
        let marked = original.start..original.start + prior.text.len();
        let left = a.min(marked.start);
        let right = b.max(marked.end);
        let mut result = String::from(&shown[left..a]);
        let prefix = result.len();
        result.push_str(text);
        result.push_str(&shown[b..right]);
        Some(Replacement {
            range: left..original.end + (right - marked.end),
            text: result,
            prefix,
        })
    }
}
fn span(range: Range<usize>) -> Span {
    Span {
        anchor: Mark {
            byte: range.start,
            upstream: false,
        },
        focus: Mark {
            byte: range.end,
            upstream: true,
        },
    }
}
impl Editor {
    pub fn native_start(&mut self, selection: Range<usize>) -> bool {
        if self.native.is_some() {
            return false;
        }
        let base = NativeBase::capture(self, selection.clone());
        let Some(target) = base.replacement(self.committed(), selection, "") else {
            return false;
        };
        if base.prior.is_none() {
            self.set_span(base.replacement_span(target.range));
            self.ime_open();
        }
        self.native = Some(base);
        true
    }
    pub fn native_preedit(&mut self, text: &str, cursor: Option<(usize, usize)>) -> bool {
        let Some(base) = &self.native else {
            return self.ime_preedit(text, cursor);
        };
        let Some(change) = base.replacement(self.committed(), base.selection.clone(), text) else {
            return false;
        };
        self.state.span = base.replacement_span(change.range);
        let cursor = cursor.or(Some((text.len(), text.len()))).map(|(a, b)| {
            (
                change.prefix + floor(text, a),
                change.prefix + ceil(text, b),
            )
        });
        self.ime_preedit(&change.text, cursor)
    }
    pub fn native_commit(&mut self, text: &str, selection: Range<usize>) -> bool {
        let direct;
        let base = if let Some(b) = &self.native {
            b
        } else {
            direct = NativeBase::capture(self, selection.clone());
            &direct
        };
        let Some(change) = base.replacement(self.committed(), selection, text) else {
            return false;
        };
        let old = if base.prior.is_some() {
            base.span
        } else {
            base.replacement_span(change.range.clone())
        };
        let caret = change.range.start + change.prefix + text.len();
        self.ime_close();
        self.state.span = old;
        let prior_steps = self.undo_depth();
        self.replace(change.range, &change.text);
        let new = Span::collapsed(ceil(self.committed(), caret));
        self.state.span = new;
        if self.undo_depth() > prior_steps {
            self.state.undo.last_mut().expect("new edit").new = new;
        }
        true
    }
    pub fn native_cancel(&mut self) -> bool {
        let Some(base) = self.native.take() else {
            return self.ime_cancel();
        };
        self.state.span = base.span;
        self.state.draft = base.prior;
        self.state.phase = if self.state.draft.is_some() {
            base.phase
        } else {
            InputPhase::Closed
        };
        self.state.preferred_x = None;
        true
    }
}
