//! On Windows, a crossterm session ends with the console input mode its caller had (crossterm's own
//! `disable_raw_mode` turns echo back on). This binary sets the mode, then runs itself as a child on
//! the same console, with `CONOUT$` as stdout so `init` sees a terminal, and reads the mode after.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use crossterm_winapi::{ConsoleMode, Handle};
    use io::ErrorKind::PermissionDenied;
    use std::{env, fs::OpenOptions, io, process, thread, time::Duration, time::Instant};

    const ENABLE_LINE_INPUT: u32 = 0x2;
    const ENABLE_ECHO_INPUT: u32 = 0x4;
    const NOT_RAW: u32 = 0x1 | ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT; // and processed input
    let found = Handle::current_in_handle().map(ConsoleMode::from);

    // The child runs one case, reports it on stderr, and panics (exits nonzero) if it went wrong.
    let arg = env::args().nth(1).unwrap_or_default();
    if let Some(case) = arg.strip_prefix("--child=") {
        match (case, bevy_ratatui::CrosstermContext::init()) {
            ("teardown", Ok(context)) => {
                let mode = found.and_then(|c| c.mode()).expect("GetConsoleMode");
                assert_eq!(mode & NOT_RAW, 0, "teardown: not raw: {mode:#x}");
                drop(context);
                eprintln!("teardown: init succeeded, raw in the session ({mode:#x})");
            }
            ("rollback", Err(err)) => {
                // The write to the read-only `CONOUT$` is refused: no `CONIN$` call failed first.
                let refused = err
                    .downcast_ref::<io::Error>()
                    .filter(|e| e.kind() == PermissionDenied);
                let refused = refused.filter(|e| !e.to_string().contains("CONIN$"));
                let refused =
                    refused.unwrap_or_else(|| panic!("rollback: failed elsewhere: {err}"));
                eprintln!("rollback: init failed entering the alternate screen: {refused}");
            }
            ("suspend", Ok(mut context)) => {
                let set: u32 = env::args()
                    .nth(2)
                    .and_then(|s| s.parse().ok())
                    .expect("expected mode arg");
                let console = found.expect("CONIN$");
                let mode = || console.mode().expect("GetConsoleMode");
                let m1 = mode();
                assert!(context.is_active(), "suspend: inactive after init");
                assert_eq!(m1 & NOT_RAW, 0, "suspend: not raw after init: {m1:#x}");
                context.suspend().expect("suspend 1");
                let m2 = mode();
                assert!(!context.is_active(), "suspend: active after suspend 1");
                assert_eq!(m2, set, "suspend: after suspend 1: {m2:#x}, set {set:#x}");
                context.resume().expect("resume");
                let m3 = mode();
                assert!(context.is_active(), "suspend: inactive after resume");
                assert_eq!(m3 & NOT_RAW, 0, "suspend: not raw after resume: {m3:#x}");
                context.suspend().expect("suspend 2");
                let m4 = mode();
                assert!(!context.is_active(), "suspend: active after suspend 2");
                assert_eq!(m4, set, "suspend: after suspend 2: {m4:#x}, set {set:#x}");
                drop(context);
                let m5 = mode();
                assert_eq!(m5, set, "suspend: after drop: {m5:#x}, set {set:#x}");
                eprintln!(
                    "suspend: init raw ({m1:#x}), suspend1 ({m2:#x}), resume raw ({m3:#x}), \
                     suspend2 ({m4:#x}), drop ({m5:#x})"
                );
            }
            (case, res) => panic!("{case}: unexpected init result: {:?}", res.map(drop)),
        }
        return;
    }

    let (console, parent) = match found.and_then(|c| c.mode().map(|mode| (c, mode))) {
        Ok(found) => found,
        Err(err) => return println!("console_mode: SKIPPED, no console on CONIN$ ({err})"),
    };
    let set = (parent | ENABLE_LINE_INPUT) & !ENABLE_ECHO_INPUT;
    console.set_mode(set).expect("SetConsoleMode");

    // A read-only `CONOUT$` is a terminal that refuses writes, so entering the alternate screen
    // fails and `init` rolls back, if crossterm writes it as an escape, not through the console API.
    let run = |case: &str, write: bool| -> Result<(), String> {
        let fail = |e: io::Error| format!("{case}: {e}");
        let stdout = OpenOptions::new().read(true).write(write).open("CONOUT$");
        let mut child = process::Command::new(env::current_exe().map_err(fail)?)
            .arg(format!("--child={case}"))
            .arg(set.to_string())
            .stdin(process::Stdio::null())
            .stdout(stdout.map_err(fail)?)
            .stderr(process::Stdio::piped())
            .spawn()
            .map_err(fail)?;
        let deadline = Instant::now() + Duration::from_secs(60);
        while child.try_wait().map_err(fail)?.is_none() {
            if Instant::now() > deadline {
                let reaped = child.kill().and_then(|()| child.wait());
                return Err(format!("{case}: hung for 60 s; killed: {reaped:?}"));
            }
            thread::sleep(Duration::from_millis(50));
        }
        let child = child.wait_with_output().map_err(fail)?;
        let after = console.mode().map_err(fail)?;
        let report = String::from_utf8_lossy(&child.stderr).trim().to_owned();
        println!("console_mode: {report} -> mode {after:#x}, set {set:#x}");
        match (child.status.success(), after == set) {
            (false, _) => Err(format!("{case}: the child failed: {report}")),
            (_, false) => Err(format!("{case}: the session changed the input mode")),
            _ => Ok(()),
        }
    };
    let outcome = run("teardown", true)
        .and_then(|()| run("rollback", false))
        .and_then(|()| run("suspend", true));
    // The parent's mode back, and checked, before any failure is reported.
    let restored = match console.set_mode(parent).and_then(|()| console.mode()) {
        Ok(mode) if mode == parent => Ok(()),
        other => Err(format!("restoring mode {parent:#x}: {other:x?}")),
    };
    let failures = Vec::from_iter([outcome, restored].into_iter().flat_map(Result::err));
    assert!(failures.is_empty(), "console_mode: {}", failures.join("; "));
}
