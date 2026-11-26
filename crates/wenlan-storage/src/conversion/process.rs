use anyhow::{Result, ensure};
use std::{
    ffi::OsString,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

fn check_deadline(start: Instant, timeout: Duration, cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Acquire), "conversion cancelled");
    ensure!(start.elapsed() < timeout, "conversion timed out");
    Ok(())
}

#[cfg(windows)]
#[allow(unsafe_code)]
pub(super) fn run(
    exe: &Path,
    args: &[OsString],
    cwd: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<()> {
    use std::{
        ffi::OsStr,
        io,
        mem::size_of,
        os::windows::{
            ffi::OsStrExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        ptr::null,
    };
    use windows_sys::Win32::{
        Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::{JobObjects::*, Threading::*},
    };

    fn wide(s: &OsStr) -> Result<Vec<u16>> {
        let mut v: Vec<_> = s.encode_wide().collect();
        ensure!(!v.contains(&0), "NUL in process argument");
        v.push(0);
        Ok(v)
    }
    // MSVCRT command line quoting. No command shell interprets these arguments.
    fn quoted(s: &OsStr, out: &mut Vec<u16>) -> Result<()> {
        let wide = wide(s)?;
        out.push(34);
        let mut slashes = 0;
        for &ch in &wide[..wide.len() - 1] {
            match ch {
                92 => slashes += 1,
                34 => {
                    out.extend(std::iter::repeat_n(92, slashes * 2 + 1));
                    out.push(ch);
                    slashes = 0;
                }
                _ => {
                    out.extend(std::iter::repeat_n(92, slashes));
                    out.push(ch);
                    slashes = 0;
                }
            }
        }
        out.extend(std::iter::repeat_n(92, slashes * 2));
        out.push(34);
        Ok(())
    }
    check_deadline(Instant::now(), timeout, cancel)?;
    let executable = wide(exe.as_os_str())?;
    let directory = wide(cwd.as_os_str())?;
    let mut command = Vec::new();
    quoted(exe.as_os_str(), &mut command)?;
    for arg in args {
        command.push(32);
        quoted(arg, &mut command)?;
    }
    command.push(0);
    // All UTF-16 buffers and initialized structures outlive the calls. OwnedHandle
    // takes each successful Win32 handle exactly once. The child cannot run until
    // it belongs to the kill-on-close job, including when assignment fails.
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        if SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&limits) as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            ..Default::default()
        };
        let mut info = PROCESS_INFORMATION::default();
        if CreateProcessW(
            executable.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_NO_WINDOW | CREATE_SUSPENDED,
            null(),
            directory.as_ptr(),
            &startup,
            &mut info,
        ) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        let process = OwnedHandle::from_raw_handle(info.hProcess);
        let main_thread = OwnedHandle::from_raw_handle(info.hThread);
        if AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) == 0 {
            let err = io::Error::last_os_error();
            TerminateProcess(process.as_raw_handle(), 1);
            return Err(err.into());
        }
        if ResumeThread(main_thread.as_raw_handle()) == u32::MAX {
            return Err(io::Error::last_os_error().into());
        }
        let start = Instant::now();
        loop {
            match WaitForSingleObject(process.as_raw_handle(), 25) {
                WAIT_OBJECT_0 => break,
                WAIT_TIMEOUT => {
                    if let Err(e) = check_deadline(start, timeout, cancel) {
                        TerminateJobObject(job.as_raw_handle(), 1);
                        WaitForSingleObject(process.as_raw_handle(), 5000);
                        return Err(e);
                    }
                }
                _ => return Err(io::Error::last_os_error().into()),
            }
        }
        let mut code = 0;
        if GetExitCodeProcess(process.as_raw_handle(), &mut code) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        ensure!(code == 0, "conversion process exited with {code}");
    }
    Ok(())
}

#[cfg(unix)]
#[allow(unsafe_code)]
pub(super) fn run(
    exe: &Path,
    args: &[OsString],
    cwd: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<()> {
    use std::{
        os::unix::process::CommandExt,
        process::{Child, Command, Stdio},
    };
    struct Group(Child);
    impl Drop for Group {
        fn drop(&mut self) {
            // The child is its own process-group leader. Kill the entire group
            // before reaping the leader on error, cancellation or timeout.
            unsafe {
                libc::kill(-(self.0.id() as i32), libc::SIGKILL);
            }
            let _ = self.0.wait();
        }
    }
    check_deadline(Instant::now(), timeout, cancel)?;
    let child = Command::new(exe)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    let start = Instant::now();
    let mut group = Group(child);
    loop {
        if let Some(status) = group.0.try_wait()? {
            ensure!(status.success(), "conversion process exited {status}");
            return Ok(());
        }
        check_deadline(start, timeout, cancel)?;
        std::thread::sleep(Duration::from_millis(25));
    }
}
