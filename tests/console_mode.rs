//! On Windows, a crossterm session ends with the console input mode its caller had (crossterm's own
//! `disable_raw_mode` turns echo back on). This binary sets the mode, then runs itself as a child on
//! the same console, with `CONOUT$` as stdout so `init` sees a terminal, and reads the mode after.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    use crossterm_winapi::{ConsoleMode, Handle};
    use std::{env, fs::OpenOptions, process::Command};

    if let Ok(case) = env::var("CONSOLE_MODE_CASE") {
        let ok = bevy_ratatui::CrosstermContext::init().is_ok(); // and dropped at once
        return eprintln!("{case}: init {}", if ok { "succeeded" } else { "failed" });
    }
    const ENABLE_LINE_INPUT: u32 = 0x2;
    const ENABLE_ECHO_INPUT: u32 = 0x4;

    /// Sets the parent's mode back however the test ends.
    struct Restore(ConsoleMode, u32);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Err(err) = self.0.set_mode(self.1) {
                eprintln!("console_mode: restoring mode {:#x}: {err}", self.1);
            }
        }
    }
    let found = Handle::current_in_handle().map(ConsoleMode::from);
    let (console, parent) = match found.and_then(|c| c.mode().map(|mode| (c, mode))) {
        Ok(found) => found,
        Err(err) => return println!("console_mode: SKIPPED, no console on CONIN$ ({err})"),
    };
    let _restore = Restore(console.clone(), parent);
    let set = (parent | ENABLE_LINE_INPUT) & !ENABLE_ECHO_INPUT;
    console.set_mode(set).expect("SetConsoleMode");

    // A read-only `CONOUT$` is a terminal that refuses writes, so entering the alternate screen
    // fails and `init` rolls back, if crossterm writes it as an escape, not through the console API.
    for (case, write) in [("teardown", true), ("rollback", false)] {
        let stdout = OpenOptions::new().read(true).write(write).open("CONOUT$");
        let child = Command::new(env::current_exe().expect("the test binary"))
            .env("CONSOLE_MODE_CASE", case)
            .stdout(stdout.expect("CONOUT$"))
            .output()
            .expect("the child");
        let after = console.mode().expect("GetConsoleMode");
        let report = String::from_utf8_lossy(&child.stderr).trim().to_owned();
        println!("console_mode: {report} -> mode {after:#x}, set {set:#x}");
        if case == "rollback" && report.contains("succeeded") {
            println!("console_mode: rollback NOT exercised: the alternate screen did not fail");
        }
        assert!(child.status.success(), "{case}: the child failed: {report}");
        assert_eq!(after, set, "{case}: the session changed the input mode");
    }
}
