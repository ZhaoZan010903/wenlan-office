//! Native process fixture for LibreOffice invocation and process-tree tests.
use std::{env, fs, path::PathBuf, process::Command, thread, time::Duration};

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let exe = env::current_exe().unwrap();
    let fixtures = exe.parent().unwrap();
    if args[0] == "--child" {
        thread::sleep(Duration::from_millis(1600));
        fs::write(&args[1], b"child survived").unwrap();
        return;
    }
    if args[0] == "--parent" {
        let _child = Command::new(exe)
            .args(["--child".as_ref(), args[1].as_os_str()])
            .spawn()
            .unwrap();
        fs::write(&args[2], b"spawned").unwrap();
        thread::sleep(Duration::from_secs(30));
        return;
    }
    let work = env::current_dir().unwrap();
    assert!(
        args[0]
            .to_str()
            .unwrap()
            .starts_with("-env:UserInstallation=file:")
    );
    assert!(args.iter().any(|a| a == "--headless"));
    let out = args.iter().position(|a| a == "--outdir").unwrap();
    assert_eq!(PathBuf::from(&args[out + 1]), work);
    assert_eq!(
        PathBuf::from(args.last().unwrap()),
        work.join("document.rtf")
    );
    assert!(args.iter().any(|a| a == "docx:Office Open XML Text"));
    let settings = fs::read_to_string(work.join("profile/user/registrymodifications.xcu")).unwrap();
    assert!(
        settings.contains("DisableMacrosExecution")
            && settings.contains(">true<")
            && settings.contains("MacroSecurityLevel")
            && settings.contains(">3<")
    );
    let input = fs::read_to_string(&args[out + 2]).unwrap();
    if input.contains("fail") {
        std::process::exit(7)
    }
    if input.contains("missing") {
        return;
    }
    if input.contains("corrupt") {
        fs::write(work.join("document.docx"), b"PK broken").unwrap();
        return;
    }
    fs::copy(fixtures.join("expected.docx"), work.join("document.docx")).unwrap();
}
