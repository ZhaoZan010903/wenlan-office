use windows::{
    Win32::{
        System::{Com::*, Variant::VARIANT},
        UI::{Input::KeyboardAndMouse::HKL, TextServices::*},
    },
    core::{GUID, Interface, Result as WResult},
};
pub(super) struct Profile(
    ITfInputProcessorProfileMgr,
    TF_INPUTPROCESSORPROFILE,
    ITfThreadMgr,
    u32,
    Vec<(ITfCompartment, VARIANT)>,
);
thread_local! {static PINYIN:std::cell::RefCell<Option<Profile>>=const{std::cell::RefCell::new(None)};}
/// Explicit acceptance-probe operation; scope is this process and UI apartment.
pub fn use_test_pinyin() -> Result<(), String> {
    if PINYIN.with(|p| p.borrow().is_some()) {
        return Ok(());
    }
    let guard = Profile::pinyin().map_err(|e| e.to_string())?;
    PINYIN.with(|s| *s.borrow_mut() = Some(guard));
    Ok(())
}
pub(super) fn restore() {
    drop(PINYIN.with(|s| s.borrow_mut().take()));
}
impl Profile {
    #[allow(
        unsafe_code,
        reason = "Select the installed Microsoft Pinyin profile for this test process only"
    )]
    pub(super) fn pinyin() -> WResult<Self> {
        // SAFETY: These TSF objects are used on the host's active STA. Each GUID,
        // profile output and VARIANT remains live for the call that borrows it.
        unsafe {
            let m: ITfInputProcessorProfileMgr =
                CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)?;
            let mut old = TF_INPUTPROCESSORPROFILE::default();
            m.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut old)?;
            let cls = GUID::from_u128(0x81d4e9c9_1d3b_41bc_9e6c_4b40bf79e35e);
            let profile = GUID::from_u128(0xfa550b04_5ad7_411f_a5ac_ca038ec515d7);
            let manager: ITfThreadMgr =
                CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
            let client = manager.Activate()?;
            let mut guard = Self(m, old, manager, client, vec![]);
            guard.0.ActivateProfile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                0x0804,
                &cls,
                &profile,
                HKL::default(),
                TF_IPPMF_FORPROCESS | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE,
            )?;
            let cm = guard.2.cast::<ITfCompartmentMgr>()?;
            for guid in [
                &GUID_COMPARTMENT_KEYBOARD_OPENCLOSE,
                &GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION,
            ] {
                let c = cm.GetCompartment(guid)?;
                let old = c.GetValue()?;
                guard.4.push((c.clone(), old));
                c.SetValue(client, &VARIANT::from(1_i32))?;
            }
            Ok(guard)
        }
    }
}
impl Drop for Profile {
    #[allow(
        unsafe_code,
        reason = "Restore the profile originally returned by this process-local TSF manager"
    )]
    fn drop(&mut self) {
        let p = &self.1;
        // SAFETY: This thread-local guard still owns the interfaces, activation ID,
        // saved profile and VARIANTs. Deactivate balances its successful activation.
        unsafe {
            for (c, value) in self.4.iter().rev() {
                let _ = c.SetValue(self.3, value);
            }
            let _ = self.2.Deactivate();
            let _ = self.0.ActivateProfile(
                p.dwProfileType,
                p.langid,
                &p.clsid,
                &p.guidProfile,
                p.hkl,
                TF_IPPMF_FORPROCESS | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE,
            );
        }
    }
}
