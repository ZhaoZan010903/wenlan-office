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
#[allow(unsafe_code, reason = "Win32 job, process and thread handle FFI")]
pub(super) fn run(
    exe: &Path,
    args: &[OsString],
    cwd: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<()> {
    use std::{
        ffi::OsStr,
        fs::{self, File},
        io,
        mem::size_of,
        os::windows::{
            ffi::OsStrExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT},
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
    // SAFETY: both optional arguments may be null for a private unnamed job.
    let raw = unsafe { CreateJobObjectW(null(), null()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error().into());
    }
    // SAFETY: a successful creation transferred one owned, non-null handle.
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    // SAFETY: job remains open. The information class, structure, and size match.
    if unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&limits) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    let diag_path = cwd.join("conversion-stderr.log");
    let diag_file = File::create(&diag_path)?;
    // SAFETY: diag_file is a valid owned file handle created for child stderr/stdout capture.
    let inherit_ok = unsafe {
        SetHandleInformation(
            diag_file.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        )
    } != 0;
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        dwFlags: if inherit_ok { STARTF_USESTDHANDLES } else { 0 },
        hStdInput: null_mut(),
        hStdOutput: if inherit_ok {
            diag_file.as_raw_handle()
        } else {
            null_mut()
        },
        hStdError: if inherit_ok {
            diag_file.as_raw_handle()
        } else {
            null_mut()
        },
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: the UTF-16 buffers are NUL-terminated and remain live. command is
    // mutable, startup.cb matches its structure, and info is a valid output.
    if unsafe {
        CreateProcessW(
            executable.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            if inherit_ok { 1 } else { 0 },
            CREATE_NO_WINDOW | CREATE_SUSPENDED,
            null(),
            directory.as_ptr(),
            &startup,
            &mut info,
        )
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    drop(diag_file);
    // SAFETY: CreateProcessW succeeded and transferred these two distinct handles.
    let (process, main_thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(info.hProcess),
            OwnedHandle::from_raw_handle(info.hThread),
        )
    };
    // SAFETY: the job and the still-suspended child are both owned here.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) } == 0 {
        let err = io::Error::last_os_error();
        // SAFETY: this is our suspended process, before it could spawn children.
        unsafe {
            TerminateProcess(process.as_raw_handle(), 1);
        }
        return Err(err.into());
    }
    // SAFETY: main_thread owns the primary thread returned for this suspended child.
    if unsafe { ResumeThread(main_thread.as_raw_handle()) } == u32::MAX {
        return Err(io::Error::last_os_error().into());
    }
    let start = Instant::now();
    loop {
        // SAFETY: process stays open for the full wait, including cancellation.
        match unsafe { WaitForSingleObject(process.as_raw_handle(), 25) } {
            WAIT_OBJECT_0 => break,
            WAIT_TIMEOUT => {
                if let Err(e) = check_deadline(start, timeout, cancel) {
                    // SAFETY: both handles still refer to the same owned job and child.
                    unsafe {
                        TerminateJobObject(job.as_raw_handle(), 1);
                        WaitForSingleObject(process.as_raw_handle(), 5000);
                    }
                    return Err(e);
                }
            }
            _ => return Err(io::Error::last_os_error().into()),
        }
    }
    let mut code = 0;
    // SAFETY: the signaled process is still owned and code is a writable DWORD.
    if unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    if code != 0 {
        let diag = fs::read(&diag_path)
            .ok()
            .map(|b| {
                let s = String::from_utf8_lossy(&b[..b.len().min(4096)]);
                s.trim().replace('\r', "")
            })
            .filter(|s| !s.is_empty());
        let _ = fs::remove_file(&diag_path);
        match diag {
            Some(detail) => anyhow::bail!("conversion process exited with {code}: {detail}"),
            None => anyhow::bail!("conversion process exited with {code}"),
        }
    }
    let _ = fs::remove_file(&diag_path);
    Ok(())
}

#[cfg(unix)]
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
    struct Group {
        child: Child,
        armed: bool,
    }
    impl Group {
        fn stop(&mut self) {
            if !self.armed {
                return;
            }
            self.armed = false;
            // SAFETY: process_group(0) made this child the group leader. No wait
            // has reaped it, so the kernel cannot reuse its PID as another PGID.
            #[allow(unsafe_code, reason = "POSIX process-group termination")]
            unsafe {
                libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL);
            }
        }
        fn exited(&mut self) -> std::io::Result<bool> {
            // WNOWAIT keeps the PID reserved so stop() can signal remaining
            // descendants even if the converter's main process already exited.
            let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
            let pid = self.child.id();
            // SAFETY: info is correctly sized and aligned; waitid writes SIGCHLD
            // information for this child, leaving the exit status available.
            #[allow(unsafe_code, reason = "POSIX non-reaping child status observation")]
            let rc = unsafe {
                libc::waitid(
                    libc::P_PID,
                    pid as libc::id_t,
                    info.as_mut_ptr(),
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if rc != 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::Interrupted {
                    return Ok(false);
                }
                if err.raw_os_error() == Some(libc::ECHILD) {
                    self.armed = false;
                }
                return Err(err);
            }
            // SAFETY: waitid succeeded with WEXITED and an initially zeroed buffer;
            // si_pid identifies the child or is zero when no event was available.
            #[allow(unsafe_code, reason = "read the SIGCHLD member populated by waitid")]
            let reported = unsafe { info.assume_init_ref().si_pid() };
            Ok(reported == pid as libc::pid_t)
        }
    }
    impl Drop for Group {
        fn drop(&mut self) {
            if self.armed {
                self.stop();
                let _ = self.child.wait();
            }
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
    let mut group = Group { child, armed: true };
    loop {
        if group.exited()? {
            group.stop();
            let status = group.child.wait()?;
            ensure!(status.success(), "conversion process exited {status}");
            return Ok(());
        }
        check_deadline(start, timeout, cancel)?;
        std::thread::sleep(Duration::from_millis(25));
    }
}
