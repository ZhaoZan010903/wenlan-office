//! STA-only plain-text TSF store. Never hold a RefCell borrow across a COM call.
use super::{ImeEvent, PixelRect, Snapshot, replacement};
use std::{cell::RefCell, ops::Range, rc::Rc};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::{ClientToScreen, ScreenToClient},
        System::Com::{FORMATETC, IDataObject},
        UI::TextServices::*,
    },
    core::{
        self as wcore, BOOL, GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR, Ref, implement,
    },
};

type R<T> = wcore::Result<T>;
pub(super) type Shared = Rc<RefCell<State>>;
fn error(hr: HRESULT) -> wcore::Error {
    wcore::Error::from_hresult(hr)
}
fn nonnull<T>(p: *mut T) -> R<*mut T> {
    if p.is_null() {
        Err(error(E_POINTER))
    } else {
        Ok(p)
    }
}
#[allow(
    unsafe_code,
    reason = "TSF supplies caller-owned writable outputs for the duration of each COM method"
)]
fn out<T>(p: *mut T, value: T) -> R<()> {
    // SAFETY: Callers pass the COM method's writable, aligned output slot of type T.
    // A missing slot is rejected before the write; no previous value is read.
    unsafe { nonnull(p)?.write(value) };
    Ok(())
}
fn boundary(text: &[u16], at: usize) -> bool {
    at <= text.len() && (at == 0 || at == text.len() || !(0xdc00..=0xdfff).contains(&text[at]))
}

#[derive(Clone)]
struct Base {
    text: Vec<u16>,
    sel: Range<usize>,
    active_at_start: bool,
}
pub(super) struct State {
    pub hwnd: HWND,
    pub layout: Snapshot,
    pub text: Vec<u16>,
    pub selection: Range<usize>,
    pub active_at_start: bool,
    pub events: Vec<ImeEvent>,
    pub sink: Option<(Rc<ITextStoreACPSink>, u32)>,
    sink_identity: Option<usize>,
    lock: u32,
    pending: u32,
    composition: Option<Base>,
    transaction: Option<Base>,
    last_preview: Option<ImeEvent>,
    pub geometry_queries: u64,
    pub focused: bool,
    pub cancelling: bool,
}
impl State {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            layout: Snapshot::default(),
            text: vec![],
            selection: 0..0,
            active_at_start: false,
            events: vec![],
            sink: None,
            sink_identity: None,
            lock: 0,
            pending: 0,
            composition: None,
            transaction: None,
            last_preview: None,
            geometry_queries: 0,
            focused: false,
            cancelling: false,
        }
    }
    fn push(&mut self, e: ImeEvent) {
        self.events.push(e);
        crate::wake_ui();
    }
    pub fn abort(&mut self) {
        if let Some(base) = self.composition.take() {
            self.text = base.text;
            self.selection = base.sel;
            self.active_at_start = base.active_at_start;
            self.transaction = None;
            self.push(ImeEvent::Cancel);
        }
    }
    fn check(&self, write: bool) -> R<()> {
        let need = if write {
            TS_LF_READWRITE.0
        } else {
            TS_LF_READ.0
        };
        if self.lock & need != need {
            Err(error(TS_E_NOLOCK))
        } else {
            Ok(())
        }
    }
    fn range(&self, a: i32, b: i32) -> R<Range<usize>> {
        let end = if b == -1 {
            self.text.len()
        } else {
            usize::try_from(b).map_err(|_| error(TS_E_INVALIDPOS))?
        };
        let start = usize::try_from(a).map_err(|_| error(TS_E_INVALIDPOS))?;
        if start > end || end > self.text.len() {
            Err(error(TS_E_INVALIDPOS))
        } else {
            Ok(start..end)
        }
    }
    fn base(&self) -> Base {
        Base {
            text: self.text.clone(),
            sel: self.selection.clone(),
            active_at_start: self.active_at_start,
        }
    }
    pub fn composing(&self) -> bool {
        self.composition.is_some()
    }
    fn change(&mut self, r: Range<usize>, chars: &[u16]) -> R<TS_TEXTCHANGE> {
        self.check(true)?;
        if !boundary(&self.text, r.start)
            || !boundary(&self.text, r.end)
            || String::from_utf16(chars).is_err()
        {
            return Err(error(TS_E_INVALIDPOS));
        }
        let new_end = r
            .start
            .checked_add(chars.len())
            .filter(|&n| n <= i32::MAX as usize)
            .ok_or_else(|| error(E_INVALIDARG))?;
        if self.text.len() - r.len() + chars.len() > i32::MAX as usize {
            return Err(error(E_INVALIDARG));
        }
        self.transaction.get_or_insert_with(|| Base {
            text: self.text.clone(),
            sel: r.clone(),
            active_at_start: self.active_at_start,
        });
        let change = TS_TEXTCHANGE {
            acpStart: r.start as i32,
            acpOldEnd: r.end as i32,
            acpNewEnd: new_end as i32,
        };
        self.text.splice(r, chars.iter().copied());
        self.selection = new_end..new_end;
        self.active_at_start = false;
        Ok(change)
    }
    fn preview(&mut self) {
        if let Some(base) = &self.composition {
            let (_, r) = replacement(&base.text, &self.text, base.sel.clone());
            let fragment = &self.text[r.clone()];
            let pos = |at: usize| {
                String::from_utf16_lossy(
                    &fragment[..at.saturating_sub(r.start).min(fragment.len())],
                )
                .len()
            };
            let text = String::from_utf16_lossy(fragment);
            let cursor = Some((pos(self.selection.start), pos(self.selection.end)));
            let ev = ImeEvent::Preedit { text, cursor };
            if self.last_preview.as_ref() != Some(&ev) {
                self.last_preview = Some(ev.clone());
                self.push(ev);
            }
        }
    }
    fn commit(&mut self, b: Base, explicit: bool) {
        if b.text == self.text {
            if explicit {
                self.push(ImeEvent::Cancel);
            }
            return;
        }
        let (selection, current) = replacement(&b.text, &self.text, b.sel);
        self.push(ImeEvent::Commit {
            selection,
            text: String::from_utf16_lossy(&self.text[current]),
        });
    }
    #[allow(
        unsafe_code,
        reason = "Transform both corners using the live owner HWND, retaining signed monitor origins"
    )]
    fn screen(&self, r: PixelRect) -> R<RECT> {
        if r == PixelRect::default() {
            return Ok(RECT::default());
        }
        let mut a = POINT {
            x: r.left,
            y: r.top,
        };
        let mut b = POINT {
            x: r.right,
            y: r.bottom,
        };
        // SAFETY: Both points are initialized, mutable locals. The host HWND is
        // an opaque OS identifier and conversion failure is propagated.
        unsafe {
            ClientToScreen(self.hwnd, &mut a).ok()?;
            ClientToScreen(self.hwnd, &mut b).ok()?;
        }
        Ok(RECT {
            left: a.x,
            top: a.y,
            right: b.x,
            bottom: b.y,
        })
    }
}
// SAFETY: windows-rs generates the two COM vtables and their ABI thunks for
// this STA-only object. All handwritten pointer handling is audited below.
#[allow(
    unsafe_code,
    reason = "The windows-rs implement macro generates COM ABI vtables for these two interfaces"
)]
mod com_object {
    use super::*;
    #[implement(ITextStoreACP, ITfContextOwnerCompositionSink, Agile = false)]
    pub(in super::super) struct Store(pub(in super::super) Shared);
}
pub(super) use com_object::Store;
use com_object::Store_Impl;
impl ITextStoreACP_Impl for Store_Impl {
    #[allow(
        unsafe_code,
        reason = "Read the interface GUID supplied by the TSF caller"
    )]
    fn AdviseSink(&self, iid: *const GUID, unk: Ref<IUnknown>, mask: u32) -> R<()> {
        // SAFETY: The ABI supplies one aligned input GUID. Short circuit on a null pointer.
        if iid.is_null() || unsafe { *iid } != ITextStoreACPSink::IID {
            return Err(error(E_INVALIDARG));
        }
        let sink = unk.ok()?.cast::<ITextStoreACPSink>()?;
        let id = sink.cast::<IUnknown>()?.as_raw() as usize;
        let mut s = self.0.borrow_mut();
        if s.sink_identity.is_some_and(|previous| previous != id) {
            return Err(error(HRESULT(0x80040201u32 as i32)));
        }
        if let Some((_, registered_mask)) = &mut s.sink {
            *registered_mask = mask;
        } else {
            s.sink_identity = Some(id);
            s.sink = Some((Rc::new(sink), mask));
        }
        Ok(())
    }
    fn UnadviseSink(&self, unk: Ref<IUnknown>) -> R<()> {
        let id = unk.ok()?.cast::<IUnknown>()?.as_raw() as usize;
        let removed = {
            let mut s = self.0.borrow_mut();
            if s.sink_identity != Some(id) {
                return Err(error(HRESULT(0x80040200u32 as i32)));
            }
            s.sink_identity = None;
            s.sink.take()
        };
        drop(removed);
        Ok(())
    }
    #[allow(
        unsafe_code,
        reason = "Grant the advised apartment-local sink a TSF document lock"
    )]
    fn RequestLock(&self, flags: u32) -> R<HRESULT> {
        let mode = flags & TS_LF_READWRITE.0;
        if mode != TS_LF_READ.0 && mode != TS_LF_READWRITE.0 {
            return Err(error(E_INVALIDARG));
        }
        let sink = {
            let mut s = self.0.borrow_mut();
            let sink = s
                .sink
                .as_ref()
                .ok_or_else(|| error(E_UNEXPECTED))?
                .0
                .clone();
            if s.lock != 0 {
                if flags & TS_LF_SYNC != 0 {
                    return Ok(TS_E_SYNCHRONOUS);
                }
                s.pending |= mode;
                return Ok(TS_S_ASYNC);
            }
            sink
        };
        let mut requested = mode;
        let mut first = None;
        loop {
            self.0.borrow_mut().lock = requested;
            // SAFETY: This STA owns a live, advised sink. The lock flags are published
            // before the synchronous callback and no RefCell borrow survives into it.
            let hr = unsafe { sink.OnLockGranted(TEXT_STORE_LOCK_FLAGS(requested)) }
                .map(|_| S_OK)
                .unwrap_or_else(|e| e.code());
            first.get_or_insert(hr);
            let mut s = self.0.borrow_mut();
            s.lock = 0;
            if s.composing() && requested == TS_LF_READWRITE.0 {
                s.preview();
                s.transaction = None;
            } else if let Some(base) = s.transaction.take() {
                s.commit(base, false);
            }
            requested = std::mem::take(&mut s.pending);
            if requested == 0 {
                break;
            }
        }
        Ok(first.unwrap_or(S_OK))
    }
    fn GetStatus(&self) -> R<TS_STATUS> {
        Ok(TS_STATUS {
            dwDynamicFlags: 0,
            dwStaticFlags: TS_SS_NOHIDDENTEXT,
        })
    }
    fn QueryInsert(&self, a: i32, b: i32, count: u32, start: *mut i32, end: *mut i32) -> R<()> {
        let s = self.0.borrow();
        let r = s.range(a, b)?;
        if s.text.len() - r.len() + count as usize > i32::MAX as usize {
            return Err(error(E_INVALIDARG));
        }
        out(start, a)?;
        out(end, b)
    }
    fn GetSelection(
        &self,
        index: u32,
        count: u32,
        sel: *mut TS_SELECTION_ACP,
        fetched: *mut u32,
    ) -> R<()> {
        let s = self.0.borrow();
        s.check(false)?;
        out(fetched, 0)?;
        if count > 0 && (index == 0 || index == TS_DEFAULT_SELECTION) {
            out(
                sel,
                TS_SELECTION_ACP {
                    acpStart: s.selection.start as i32,
                    acpEnd: s.selection.end as i32,
                    style: TS_SELECTIONSTYLE {
                        ase: if s.active_at_start {
                            TS_AE_START
                        } else {
                            TS_AE_END
                        },
                        fInterimChar: BOOL(0),
                    },
                },
            )?;
            out(fetched, 1)?
        }
        Ok(())
    }
    #[allow(
        unsafe_code,
        reason = "Copy one TSF selection from its checked input array"
    )]
    fn SetSelection(&self, count: u32, sel: *const TS_SELECTION_ACP) -> R<()> {
        let mut s = self.0.borrow_mut();
        s.check(true)?;
        if count != 1 || sel.is_null() {
            return Err(error(E_INVALIDARG));
        }
        // SAFETY: The ABI supplies count initialized selections; count is one and
        // sel was checked for null. The copy does not outlive the callback.
        let sel = unsafe { *sel };
        let r = s.range(sel.acpStart, sel.acpEnd)?;
        if !boundary(&s.text, r.start) || !boundary(&s.text, r.end) {
            return Err(error(TS_E_INVALIDPOS));
        }
        s.selection = r.clone();
        s.active_at_start = sel.style.ase == TS_AE_START;
        if s.composing() {
            s.preview();
        }
        let active_at_start = s.active_at_start;
        s.push(ImeEvent::Selection {
            range: r,
            active_at_start,
        });
        Ok(())
    }
    #[allow(
        unsafe_code,
        reason = "Copy bounded UTF-16 units into the caller's output buffer"
    )]
    fn GetText(
        &self,
        a: i32,
        b: i32,
        plain: PWSTR,
        cap: u32,
        ntext: *mut u32,
        runs: *mut TS_RUNINFO,
        rcap: u32,
        nruns: *mut u32,
        next: *mut i32,
    ) -> R<()> {
        let s = self.0.borrow();
        s.check(false)?;
        let r = s.range(a, b)?;
        let n = if cap > 0 {
            (cap as usize).min(r.len())
        } else if rcap > 0 {
            r.len()
        } else {
            0
        };
        if cap > 0 {
            nonnull(plain.0)?;
            // SAFETY: The caller owns a distinct writable buffer of cap WCHARs.
            // n is bounded by cap and the length of this borrowed source range.
            unsafe { std::ptr::copy_nonoverlapping(s.text[r.clone()].as_ptr(), plain.0, n) };
        }
        if !ntext.is_null() {
            out(ntext, if cap > 0 { n as u32 } else { 0 })?;
        }
        if rcap > 0 && n > 0 {
            out(
                runs,
                TS_RUNINFO {
                    uCount: n as u32,
                    r#type: TS_RT_PLAIN,
                },
            )?;
        }
        if !nruns.is_null() {
            out(nruns, u32::from(rcap > 0 && n > 0))?;
        }
        out(next, (r.start + n) as i32)
    }
    #[allow(
        unsafe_code,
        reason = "Borrow the counted UTF-16 input for this TSF call only"
    )]
    fn SetText(&self, _flags: u32, a: i32, b: i32, text: &PCWSTR, n: u32) -> R<TS_TEXTCHANGE> {
        let mut s = self.0.borrow_mut();
        s.check(true)?;
        let r = s.range(a, b)?;
        let count = n as usize;
        if count > isize::MAX as usize / std::mem::size_of::<u16>()
            || (s.text.len() - r.len())
                .checked_add(count)
                .is_none_or(|n| n > i32::MAX as usize)
        {
            return Err(error(E_INVALIDARG));
        }
        let chars = if n == 0 {
            &[][..]
        } else {
            if text.is_null() {
                return Err(error(E_POINTER));
            }
            // SAFETY: The COM caller supplies n readable, aligned WCHARs for this call.
            // Non-nullness and the Rust slice byte limit have both been checked.
            unsafe { std::slice::from_raw_parts(text.0, n as usize) }
        };
        s.change(r, chars)
    }
    fn InsertTextAtSelection(
        &self,
        flags: u32,
        text: &PCWSTR,
        n: u32,
        a: *mut i32,
        b: *mut i32,
        ch: *mut TS_TEXTCHANGE,
    ) -> R<()> {
        let (r, start, end) = {
            let s = self.0.borrow();
            s.check(flags & TS_IAS_QUERYONLY == 0)?;
            let r = s.selection.clone();
            let end = r
                .start
                .checked_add(n as usize)
                .filter(|e| *e <= i32::MAX as usize)
                .ok_or_else(|| error(E_INVALIDARG))?;
            (r.clone(), r.start as i32, end as i32)
        };
        if flags & TS_IAS_QUERYONLY != 0 {
            out(a, start)?;
            return out(b, end);
        }
        let change = self.SetText(0, r.start as i32, r.end as i32, text, n)?;
        if flags & TS_IAS_NOQUERY == 0 {
            out(a, start)?;
            out(b, end)?;
        }
        if !ch.is_null() {
            out(ch, change)?;
        }
        Ok(())
    }
    fn GetFormattedText(&self, _: i32, _: i32) -> R<IDataObject> {
        Err(error(E_NOTIMPL))
    }
    fn GetEmbedded(&self, _: i32, _: *const GUID, _: *const GUID) -> R<IUnknown> {
        Err(error(TS_E_NOOBJECT))
    }
    fn QueryInsertEmbedded(&self, _: *const GUID, _: *const FORMATETC) -> R<BOOL> {
        Ok(BOOL(0))
    }
    fn InsertEmbedded(&self, _: u32, _: i32, _: i32, _: Ref<IDataObject>) -> R<TS_TEXTCHANGE> {
        Err(error(TS_E_FORMAT))
    }
    fn InsertEmbeddedAtSelection(
        &self,
        _: u32,
        _: Ref<IDataObject>,
        _: *mut i32,
        _: *mut i32,
        _: *mut TS_TEXTCHANGE,
    ) -> R<()> {
        Err(error(TS_E_FORMAT))
    }
    // This plain-text view exposes no optional application attributes. TSF
    // enumerates the empty set through RetrieveRequestedAttrs.
    fn RequestSupportedAttrs(&self, _: u32, _: u32, _: *const GUID) -> R<()> {
        Ok(())
    }
    fn RequestAttrsAtPosition(&self, acp: i32, _: u32, _: *const GUID, _: u32) -> R<()> {
        self.0.borrow().range(acp, acp).map(drop)
    }
    fn RequestAttrsTransitioningAtPosition(
        &self,
        acp: i32,
        _: u32,
        _: *const GUID,
        _: u32,
    ) -> R<()> {
        self.0.borrow().range(acp, acp).map(drop)
    }
    fn FindNextAttrTransition(
        &self,
        a: i32,
        b: i32,
        _: u32,
        _: *const GUID,
        _: u32,
        p: *mut i32,
        found: *mut BOOL,
        off: *mut i32,
    ) -> R<()> {
        self.0.borrow().range(a.min(b), a.max(b))?;
        out(p, b)?;
        out(found, BOOL(0))?;
        out(off, 0)
    }
    fn RetrieveRequestedAttrs(&self, _: u32, _: *mut TS_ATTRVAL, count: *mut u32) -> R<()> {
        out(count, 0)
    }
    fn GetEndACP(&self) -> R<i32> {
        let s = self.0.borrow();
        s.check(false)?;
        Ok(s.text.len() as i32)
    }
    fn GetActiveView(&self) -> R<u32> {
        Ok(super::VIEW_COOKIE)
    }
    #[allow(
        unsafe_code,
        reason = "Read the caller's POINT and convert a stack copy to client coordinates"
    )]
    fn GetACPFromPoint(&self, v: u32, p: *const POINT, _: u32) -> R<i32> {
        let s = self.0.borrow();
        s.check(false)?;
        if v != super::VIEW_COOKIE || p.is_null() {
            return Err(error(E_INVALIDARG));
        }
        // SAFETY: p is the ABI's initialized, aligned POINT input and null was rejected.
        let mut local = unsafe { *p };
        // SAFETY: ScreenToClient writes only to this local copy. The HWND belongs to the host.
        unsafe {
            ScreenToClient(s.hwnd, &mut local).ok()?;
        }
        s.layout
            .nearest(local.x, local.y)
            .map(|v| v as i32)
            .ok_or_else(|| error(TS_E_NOLAYOUT))
    }
    fn GetTextExt(&self, v: u32, a: i32, b: i32, p: *mut RECT, clipped: *mut BOOL) -> R<()> {
        let mut s = self.0.borrow_mut();
        s.check(false)?;
        if v != super::VIEW_COOKIE {
            return Err(error(E_INVALIDARG));
        }
        let r = s.range(a, b)?;
        let (rect, cut) = s.layout.text_rect(r).ok_or_else(|| error(TS_E_NOLAYOUT))?;
        let screen = s.screen(rect)?;
        s.geometry_queries += 1;
        s.push(ImeEvent::Trace(format!(
            "GetTextExt ACP {a}..{b} screen {},{},{},{}",
            screen.left, screen.top, screen.right, screen.bottom
        )));
        out(p, screen)?;
        out(clipped, BOOL::from(cut))
    }
    fn GetScreenExt(&self, v: u32) -> R<RECT> {
        let s = self.0.borrow();
        if v != super::VIEW_COOKIE {
            return Err(error(E_INVALIDARG));
        }
        s.screen(s.layout.viewport)
    }
    fn GetWnd(&self, v: u32) -> R<HWND> {
        if v == super::VIEW_COOKIE {
            Ok(self.0.borrow().hwnd)
        } else {
            Err(error(E_INVALIDARG))
        }
    }
}

impl ITfContextOwnerCompositionSink_Impl for Store_Impl {
    fn OnStartComposition(&self, _: Ref<ITfCompositionView>) -> R<BOOL> {
        let mut s = self.0.borrow_mut();
        if s.composing() || !s.focused {
            return Ok(BOOL(0));
        }
        let base = s.transaction.take().unwrap_or_else(|| s.base());
        s.push(ImeEvent::Start {
            selection: base.sel.clone(),
        });
        s.last_preview = None;
        s.composition = Some(base);
        Ok(BOOL(1))
    }
    fn OnUpdateComposition(&self, _: Ref<ITfCompositionView>, _: Ref<ITfRange>) -> R<()> {
        self.0.borrow_mut().preview();
        Ok(())
    }
    fn OnEndComposition(&self, _: Ref<ITfCompositionView>) -> R<()> {
        let mut s = self.0.borrow_mut();
        s.transaction = None;
        if s.cancelling {
            s.abort();
        } else if let Some(base) = s.composition.take() {
            s.commit(base, true);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::IAgileObject;

    #[test]
    #[allow(
        unsafe_code,
        reason = "Use our apartment-local COM object with bounded Rust slices and stack-owned outputs"
    )]
    fn store_respects_apartment_locks_selection_direction_and_single_commit() -> R<()> {
        let state = Rc::new(RefCell::new(State::new(HWND::default())));
        let store: ITextStoreACP = Store(state.clone()).into();
        assert_eq!(
            store.cast::<IAgileObject>().unwrap_err().code(),
            E_NOINTERFACE
        );
        let composition = store.cast::<ITfContextOwnerCompositionSink>()?;
        let mut s = state.borrow_mut();
        s.focused = true;
        s.text = "甲旧字乙".encode_utf16().collect();
        drop(s);
        // SAFETY: Both interfaces point to the locally constructed object on this
        // thread. The store does not dereference optional composition-view inputs.
        unsafe {
            assert_eq!(store.GetEndACP().unwrap_err().code(), TS_E_NOLOCK);
            state.borrow_mut().lock = TS_LF_READ.0;
            assert_eq!(store.GetEndACP()?, 4);
            assert_eq!(store.SetText(0, 1, 3, &[]).unwrap_err().code(), TS_E_NOLOCK);
            state.borrow_mut().lock = TS_LF_READWRITE.0;
            let sel = TS_SELECTION_ACP {
                acpStart: 1,
                acpEnd: 3,
                style: TS_SELECTIONSTYLE {
                    ase: TS_AE_START,
                    fInterimChar: BOOL(0),
                },
            };
            store.SetSelection(&[sel])?;
            let mut got = [TS_SELECTION_ACP::default()];
            let mut count = 0;
            store.GetSelection(TS_DEFAULT_SELECTION, &mut got, &mut count)?;
            assert_eq!(count, 1);
            assert_eq!(got[0].style.ase, TS_AE_START);
            assert!(composition.OnStartComposition(None)?.as_bool());
            store.SetText(0, 1, 3, &"ni".encode_utf16().collect::<Vec<_>>())?;
            store.SetSelection(&[sel])?;
            assert!(
                matches!(state.borrow().events.last(),Some(ImeEvent::Selection{range,active_at_start:true})if range==&(1..3))
            );
            composition.OnUpdateComposition(None, None)?;
            composition.OnUpdateComposition(None, None)?;
            store.SetText(0, 1, 3, &"你好".encode_utf16().collect::<Vec<_>>())?;
            composition.OnEndComposition(None)?;
            composition.OnEndComposition(None)?;
        }
        let s = state.borrow();
        assert_eq!(String::from_utf16_lossy(&s.text), "甲你好乙");
        assert_eq!(
            s.events
                .iter()
                .filter(|e| matches!(e, ImeEvent::Preedit { .. }))
                .count(),
            1
        );
        assert_eq!(
            s.events
                .iter()
                .filter(|e| matches!(e, ImeEvent::Commit { .. }))
                .count(),
            1
        );
        assert!(s.events.contains(&ImeEvent::Commit {
            text: "你好".into(),
            selection: 1..3
        }));
        Ok(())
    }
}
