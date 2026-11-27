use super::{
    ImeEvent, Snapshot,
    store::{Shared, State, Store},
};
use std::{cell::RefCell, rc::Rc};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Threading::GetCurrentThreadId},
        UI::{Input::KeyboardAndMouse::GetFocus, TextServices::*, WindowsAndMessaging::*},
    },
    core::{self, IUnknown, Interface},
};
struct Apartment;
impl Apartment {
    #[allow(
        unsafe_code,
        reason = "Balance this UI thread's STA initialization with CoUninitialize"
    )]
    fn open() -> core::Result<Self> {
        // SAFETY: No allocator pointer is supplied. A successful STA initialization, including S_FALSE, creates one guard on this thread.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    #[allow(
        unsafe_code,
        reason = "The matching successful CoInitializeEx ran on this UI thread"
    )]
    fn drop(&mut self) {
        // SAFETY: This guard lives on the creation stack or in the UI thread's local host. Its drop balances one successful CoInitializeEx.
        unsafe { CoUninitialize() }
    }
}
struct Host {
    state: Shared,
    manager: ITfThreadMgr,
    document: ITfDocumentMgr,
    context: ITfContext,
    keys: ITfKeystrokeMgr,
    hook: HHOOK,
    previous: Option<ITfDocumentMgr>,
    _apartment: Apartment,
}
thread_local! {static HOST:RefCell<Option<Host>>=const {RefCell::new(None)};}
// AssociateFocus returns a nullable previous document even on success. The
// generated non-null return signature cannot represent that valid first use.
#[allow(
    unsafe_code,
    reason = "AssociateFocus transfers an optional owned COM reference; null is documented on first association"
)]
fn associate(
    manager: &ITfThreadMgr,
    hwnd: HWND,
    new: Option<&ITfDocumentMgr>,
) -> core::Result<Option<ITfDocumentMgr>> {
    // SAFETY: Both COM inputs live throughout the call; Host retains its associated document. The writable out slot receives null or one owned reference.
    unsafe {
        let mut raw = std::ptr::null_mut();
        (manager.vtable().AssociateFocus)(
            manager.as_raw(),
            hwnd,
            new.map_or(std::ptr::null_mut(), Interface::as_raw),
            &mut raw,
        )
        .ok()?;
        Ok((!raw.is_null()).then(|| ITfDocumentMgr::from_raw(raw)))
    }
}
#[allow(
    unsafe_code,
    reason = "Thread-local message filter checks the exact focused owner HWND before invoking its TSF keystroke manager"
)]
// SAFETY: Only WH_GETMESSAGE on the creating thread calls this hook. Negative hook codes are forwarded without accessing the message.
unsafe extern "system" fn key_filter(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 && w.0 == PM_REMOVE.0 as usize && l.0 != 0 {
        // SAFETY: WH_GETMESSAGE supplies a live, aligned MSG. Copy it before reentrant COM calls so no Rust borrow survives them.
        let mut msg = unsafe { *(l.0 as *const MSG) };
        if matches!(
            msg.message,
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP
        ) {
            let keys = HOST.with(|slot| {
                let h = slot.try_borrow().ok()?;
                let h = h.as_ref()?;
                let s = h.state.try_borrow().ok()?;
                // SAFETY: GetFocus takes no pointer and reads only the calling thread's focus.
                (s.focused && s.hwnd == msg.hwnd && unsafe { GetFocus() } == msg.hwnd)
                    .then(|| h.keys.clone())
            });
            if let Some(keys) = keys {
                let down = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN);
                // SAFETY: The cloned manager belongs to this STA. WPARAM and LPARAM are copied from the retrieved keyboard message.
                let eaten = unsafe {
                    if down {
                        keys.TestKeyDown(msg.wParam, msg.lParam).and_then(|yes| {
                            if yes.as_bool() {
                                keys.KeyDown(msg.wParam, msg.lParam)
                            } else {
                                Ok(yes)
                            }
                        })
                    } else {
                        keys.TestKeyUp(msg.wParam, msg.lParam).and_then(|yes| {
                            if yes.as_bool() {
                                keys.KeyUp(msg.wParam, msg.lParam)
                            } else {
                                Ok(yes)
                            }
                        })
                    }
                };
                if std::env::var_os("WENLAN_IME_DIAGNOSTICS").is_some() {
                    eprintln!("own-window TSF key down={down} consumed={eaten:?}");
                }
                if eaten.is_ok_and(|b| b.as_bool()) {
                    msg.message = WM_NULL;
                    msg.wParam = WPARAM(0);
                    msg.lParam = LPARAM(0);
                    // SAFETY: The hook's MSG is still owned by this call. No borrow
                    // of that message was held across the reentrant COM calls.
                    unsafe { (l.0 as *mut MSG).write(msg) };
                }
            }
        }
    }
    // SAFETY: Forward the original arguments during the callback. Windows ignores the hook handle for CallNextHookEx.
    unsafe { CallNextHookEx(None, code, w, l) }
}
#[allow(
    unsafe_code,
    reason = "Creates and owns TSF and hook resources only for an HWND of the calling STA"
)]
fn create(raw: isize) -> core::Result<Host> {
    let hwnd = HWND(raw as *mut _);
    // SAFETY: GetCurrentThreadId takes no pointer arguments or caller-owned resources.
    let tid = unsafe { GetCurrentThreadId() };
    // SAFETY: The HWND is an opaque identifier. No PID output is requested; zero or a different thread ID fails the check.
    if raw == 0 || unsafe { GetWindowThreadProcessId(hwnd, None) } != tid {
        return Err(core::Error::from_hresult(E_INVALIDARG));
    }
    let apt = Apartment::open()?;
    let manager: ITfThreadMgr =
        // SAFETY: COM is initialized on this thread. The registered TSF class is constructed without aggregation.
        unsafe { CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)? };
    // SAFETY: The live manager is activated on its own STA and issues the client ID used below.
    let client = unsafe { manager.Activate()? };
    let result = (|| -> core::Result<_> {
        // SAFETY: The document manager is created from this thread's live, active TSF manager.
        let doc = unsafe { manager.CreateDocumentMgr()? };
        let state = Rc::new(RefCell::new(State::new(hwnd)));
        let store: ITextStoreACP = Store(state.clone()).into();
        let owner: IUnknown = store.cast()?;
        let mut context = None;
        let mut cookie = 0;
        // SAFETY: The client ID belongs to this manager, the owner remains referenced and the context and cookie outputs are separate writable slots.
        unsafe {
            doc.CreateContext(client, 0, &owner, &mut context, &mut cookie)?;
        }
        let context = context.ok_or_else(|| core::Error::from_hresult(E_UNEXPECTED))?;
        let keys = manager.cast::<ITfKeystrokeMgr>()?;
        // SAFETY: The document manager created this context and both interfaces remain referenced on the same STA.
        unsafe {
            doc.Push(&context)?;
        }
        // SAFETY: key_filter has the HOOKPROC ABI and static code lifetime. The hook targets only the current thread.
        let hook = unsafe { SetWindowsHookExW(WH_GETMESSAGE, Some(key_filter), None, tid)? };
        let previous = match associate(&manager, hwnd, Some(&doc)) {
            Ok(old) => old,
            Err(e) => {
                // SAFETY: Rollback unhooks the handle just returned by SetWindowsHookExW on this thread.
                unsafe {
                    let _ = UnhookWindowsHookEx(hook);
                }
                return Err(e);
            }
        };
        Ok((doc, state, context, keys, hook, previous))
    })();
    match result {
        Ok((document, state, context, keys, hook, previous)) => Ok(Host {
            state,
            manager,
            document,
            context,
            keys,
            hook,
            previous,
            _apartment: apt,
        }),
        Err(e) => {
            // SAFETY: No Host was published. Deactivate balances the successful activation of this same manager.
            unsafe {
                let _ = manager.Deactivate();
            }
            Err(e)
        }
    }
}
pub fn attach(hwnd: isize) -> Result<(), String> {
    if HOST.with(|s| {
        s.borrow()
            .as_ref()
            .is_some_and(|h| h.state.borrow().hwnd.0 as isize == hwnd)
    }) {
        return Ok(());
    }
    detach();
    let h = create(hwnd).map_err(|e| format!("attach TSF: {e}"))?;
    HOST.with(|s| *s.borrow_mut() = Some(h));
    Ok(())
}
fn shared() -> Result<Shared, String> {
    HOST.with(|s| {
        s.borrow()
            .as_ref()
            .map(|h| h.state.clone())
            .ok_or_else(|| "TSF window is not attached on this UI thread".into())
    })
}
#[allow(
    unsafe_code,
    reason = "Focus/termination callbacks use cloned STA interfaces so reentrant TSF calls never borrow the host"
)]
pub fn focus(active: bool) -> Result<(), String> {
    let (mgr, doc, state) = HOST
        .with(|s| {
            s.borrow()
                .as_ref()
                .map(|h| (h.manager.clone(), h.document.clone(), h.state.clone()))
        })
        .ok_or("TSF window is not attached")?;
    if state.borrow().focused == active {
        return Ok(());
    }
    if !active {
        cancel()?;
    }
    state.borrow_mut().focused = active;
    // SAFETY: The thread manager and document were created on this same UI thread.
    unsafe { mgr.SetFocus(if active { Some(&doc) } else { None }) }.map_err(|e| e.to_string())?;
    if active && std::env::var_os("WENLAN_PROBE_MICROSOFT_PINYIN").is_some() {
        super::profile::use_test_pinyin()?;
    }
    Ok(())
}
#[allow(
    unsafe_code,
    reason = "Terminate only the composition in this focused text context, then restore the original document and selection"
)]
pub fn cancel() -> Result<(), String> {
    let (ctx, state) = HOST
        .with(|s| {
            s.borrow()
                .as_ref()
                .map(|h| (h.context.clone(), h.state.clone()))
        })
        .ok_or("TSF window is not attached")?;
    if !state.borrow().composing() {
        return Ok(());
    }
    state.borrow_mut().cancelling = true;
    // SAFETY: The context remains referenced on its STA. A null view requests termination of the compositions in this context.
    let result = unsafe {
        ctx.cast::<ITfContextOwnerCompositionServices>()
            .and_then(|s| s.TerminateComposition(None))
    };
    let mut s = state.borrow_mut();
    s.abort();
    s.cancelling = false;
    result.map_err(|e| e.to_string())
}
#[allow(
    unsafe_code,
    reason = "Notify the advised sink after releasing every mutable borrow of the document store"
)]
pub fn sync(snapshot: Snapshot) -> Result<(), String> {
    let state = shared()?;
    let incoming: Vec<u16> = snapshot.text.encode_utf16().collect();
    if incoming.len() > i32::MAX as usize
        || snapshot.selection.start > snapshot.selection.end
        || snapshot.selection.end > incoming.len()
    {
        return Err("invalid UTF-16 editor snapshot".into());
    }
    let (sink, change, selection, layout) = {
        let mut s = state.borrow_mut();
        let dirty = s.events.iter().any(|e| !matches!(e, ImeEvent::Trace(_)));
        // Delayed frames may describe the previous document during a TSF edit.
        // Their rectangles are not a valid layout for the new ACP sequence.
        if (s.composing() || dirty) && incoming != s.text {
            return Ok(());
        }
        let change = (incoming != s.text).then(|| {
            let (old, new) = super::replacement(&s.text, &incoming, 0..0);
            TS_TEXTCHANGE {
                acpStart: old.start as i32,
                acpOldEnd: old.end as i32,
                acpNewEnd: new.end as i32,
            }
        });
        let selection = (s.selection != snapshot.selection
            || s.active_at_start != snapshot.active_at_start)
            && !s.composing()
            && !dirty;
        let layout = s.layout != snapshot;
        if selection {
            s.selection = snapshot.selection.clone();
            s.active_at_start = snapshot.active_at_start;
        }
        s.text = incoming;
        s.layout = snapshot;
        (s.sink.clone(), change, selection, layout)
    };
    if let Some((sink, mask)) = sink {
        // SAFETY: The advised sink stays referenced on its STA. The change record lives through its synchronous call and no store borrow spans it.
        unsafe {
            if let Some(change) = change
                && mask & TS_AS_TEXT_CHANGE != 0
            {
                sink.OnTextChange(TEXT_STORE_TEXT_CHANGE_FLAGS(0), &change)
                    .map_err(|e| e.to_string())?;
            }
            if selection && mask & TS_AS_SEL_CHANGE != 0 {
                sink.OnSelectionChange().map_err(|e| e.to_string())?;
            }
            if layout && mask & TS_AS_LAYOUT_CHANGE != 0 {
                sink.OnLayoutChange(TS_LC_CHANGE, super::VIEW_COOKIE)
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    if layout && state.borrow().composing() {
        notify_owner_layout()?;
    }
    Ok(())
}
#[allow(
    unsafe_code,
    reason = "Notify the apartment-local composition context after releasing the text-store borrow"
)]
fn notify_owner_layout() -> Result<(), String> {
    let context = HOST
        .with(|s| s.borrow().as_ref().map(|h| h.context.clone()))
        .ok_or("TSF window is not attached")?;
    let services = context
        .cast::<ITfContextOwnerServices>()
        .map_err(|e| e.to_string())?;
    // SAFETY: This is the current window's active context on its UI apartment;
    // no reference or borrow into the document remains live across a callback.
    unsafe { services.OnLayoutChange() }.map_err(|e| e.to_string())
}
#[allow(
    unsafe_code,
    reason = "Notify the same advised TSF sink when client-to-screen changes without a document edit"
)]
pub fn layout_changed() -> Result<(), String> {
    let sink = shared()?.borrow().sink.clone();
    if let Some((sink, mask)) = sink
        && mask & TS_AS_LAYOUT_CHANGE != 0
    {
        // SAFETY: The advised sink stays referenced on this STA. The view cookie
        // matches the live view returned by this store's GetActiveView.
        unsafe { sink.OnLayoutChange(TS_LC_CHANGE, super::VIEW_COOKIE) }
            .map_err(|e| e.to_string())?;
    }
    if shared()?.borrow().composing() {
        notify_owner_layout()?;
    }
    Ok(())
}
pub fn drain() -> Vec<ImeEvent> {
    shared()
        .map(|s| std::mem::take(&mut s.borrow_mut().events))
        .unwrap_or_default()
}
#[allow(
    unsafe_code,
    reason = "Query TSF's active keyboard profile on the window thread without modifying system settings"
)]
pub fn profile_description() -> Result<String, String> {
    (||->core::Result<String>{let manager:ITfInputProcessorProfileMgr=
        // SAFETY: Create the registered TSF class without aggregation on the calling UI thread.
        unsafe{CoCreateInstance(&CLSID_TF_InputProcessorProfiles,None,CLSCTX_INPROC_SERVER)?};
    let mut p=TF_INPUTPROCESSORPROFILE::default();
    // SAFETY: The static category GUID and writable profile output live throughout the call.
    unsafe{manager.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD,&mut p)?;}
    let owner=HOST.with(|s|s.borrow().as_ref().map(|h|(h.manager.clone(),h.document.clone(),h.state.clone())));
    let flags=owner.map(|(manager,doc,state)|
        // SAFETY: Query the live apartment's manager with static compartment GUIDs.
        // Focus queries return opaque HWNDs used only for comparison.
        unsafe{
        let compartments=manager.cast::<ITfCompartmentMgr>()?;
        let value=|guid:&windows::core::GUID|->Option<i32>{i32::try_from(&compartments.GetCompartment(guid).ok()?.GetValue().ok()?).ok()};
        let (hwnd,sink)={let s=state.borrow();(s.hwnd,s.sink.is_some())};
        Ok::<_,core::Error>(format!("focus={} foreground={} thread={:?} document={} open={:?} conversion={:?} sink={}",GetFocus()==hwnd,GetForegroundWindow()==hwnd,manager.IsThreadFocus(),manager.GetFocus().is_ok_and(|d|d==doc),value(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE),value(&GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION),sink))
    }).transpose()?.unwrap_or_default();Ok(format!("lang={:04x} clsid={:?} profile={:?} {flags}",p.langid,p.clsid,p.guidProfile))})().map_err(|e|e.to_string())
}
#[allow(
    unsafe_code,
    reason = "Release only this window's hook and context, restoring its previous TSF association"
)]
pub fn detach() {
    super::profile::restore();
    if let Some(h) = HOST.with(|s| s.borrow_mut().take()) {
        let hwnd = h.state.borrow().hwnd;
        let was_focused = h.state.borrow().focused;
        h.state.borrow_mut().focused = false;
        // SAFETY: The removed host owns this hook on the installing thread.
        unsafe {
            let _ = UnhookWindowsHookEx(h.hook);
        }
        let _ = associate(&h.manager, hwnd, h.previous.as_ref());
        // SAFETY: The manager, document and saved association are still live on the active STA; Pop and Deactivate match attach.
        unsafe {
            if was_focused {
                let _ = h.manager.SetFocus(h.previous.as_ref());
            }
            let _ = h.document.Pop(TF_POPF_ALL);
            let _ = h.manager.Deactivate();
        }
    }
}
