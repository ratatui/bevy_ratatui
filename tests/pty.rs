//! Real pseudo-terminal lifecycle tests: `tests/pty.py` drives this binary once per scenario
//! under a PTY, answers terminal queries on the wire, and asserts exact escape bytes and termios.

fn main() {
    #[cfg(all(unix, feature = "crossterm"))]
    match std::env::var("PTY_SCENARIO") {
        Ok(scenario) => scenario::run(&scenario),
        Err(_) => {
            let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pty.py");
            let exe = std::env::current_exe().expect("the test binary");
            let status = std::process::Command::new("python3")
                .arg(script)
                .arg(exe)
                .status();
            assert!(status.expect("python3").success(), "pty scenarios failed");
        }
    }
}

#[cfg(all(unix, feature = "crossterm"))]
mod scenario {
    use std::{
        io::{Write, stdin},
        panic, process,
        sync::Barrier,
        thread,
    };

    use bevy::{
        app::PluginGroupBuilder,
        ecs::schedule::{LogLevel, ScheduleBuildSettings},
        prelude::*,
    };
    use bevy_ratatui::{
        ContextSystems, CrosstermContext, TerminalContextPlugin, TerminalKeysPlugin,
        TerminalMode::{self, Focus, Kitty, Mouse, Paste},
        TerminalMousePlugin, TerminalPlugins,
        event::{InputSet, TerminalModeFailed},
    };

    fn report(phase: &str) {
        // Inherit stdin (the live slave), even when stdout is a full second terminal or a file.
        let status = process::Command::new(std::env::var_os("PTY_PYTHON").expect("driver python"))
            .args([concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pty.py"), phase])
            .status();
        if !status.is_ok_and(|s| s.success()) {
            process::exit(1);
        }
    }

    pub fn run(scenario: &str) {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            report("panicking");
            previous(info);
        }));
        if let Err(payload) = panic::catch_unwind(|| execute(scenario)) {
            report("unwound");
            panic::resume_unwind(payload);
        }
        report("returned");
    }

    fn execute(scenario: &str) {
        match scenario {
            "exit" => {
                app(true, true, |mut exit: MessageWriter<AppExit>| {
                    exit.write_default();
                });
                eprint!("<RUN-RETURNED>");
                panic!("unrelated panic after the app");
            }
            "retained_exit" => {
                let mut app = App::new();
                app.add_plugins((MinimalPlugins, plugins(true, true)))
                    .add_systems(
                        Update,
                        (draw, |mut exit: MessageWriter<AppExit>| {
                            exit.write_default();
                        })
                            .chain(),
                    );
                app.finish();
                app.update();
                let context = app.world().get_resource::<CrosstermContext>();
                assert!(
                    context.is_some_and(|c| !c.is_active()),
                    "no ended context after exit"
                );
                eprint!("<APP-ALIVE>");
                snapshot();
                drop(app);
            }
            "panic" => app(true, true, || panic!("main thread panic")),
            "worker_panic" => app(true, true, |mut exit: MessageWriter<AppExit>| {
                let _ = thread::spawn(|| panic!("worker thread panic")).join();
                exit.write_default();
            }),
            "abort" => {
                let previous = panic::take_hook();
                panic::set_hook(Box::new(move |info| {
                    eprint!("<USER-HOOK>");
                    previous(info);
                    process::abort();
                }));
                app(true, true, || panic!("panic before abort"));
            }
            "hook_after" => {
                App::new()
                    .add_plugins((MinimalPlugins, plugins(false, false)))
                    .add_systems(PostStartup, || {
                        let previous = panic::take_hook();
                        panic::set_hook(Box::new(move |info| {
                            eprint!("<LATE-HOOK>");
                            previous(info);
                        }));
                    })
                    .add_systems(Update, (draw, || panic!("panic after a late hook")).chain())
                    .run();
            }
            "preexisting_insert" | "preexisting_pre_startup" => {
                let context = CrosstermContext::init().expect("a context");
                let mut app = App::new();
                app.add_plugins((MinimalPlugins, plugins(true, true)));
                strict_startup(&mut app, true);
                if scenario == "preexisting_insert" {
                    app.insert_resource(context);
                } else {
                    let mut context = Some(context);
                    app.add_systems(
                        PreStartup,
                        (move |mut commands: Commands| {
                            if let Some(context) = context.take() {
                                commands.insert_resource(context);
                            }
                        })
                        .before(ContextSystems),
                    );
                }
                app.add_systems(
                    Update,
                    (draw, |mut exit: MessageWriter<AppExit>| {
                        exit.write_default();
                    })
                        .chain(),
                )
                .run();
            }
            "startup_context" => {
                let mut app = App::new();
                app.add_plugins((MinimalPlugins, plugins(true, true)));
                strict_startup(&mut app, false);
                app.add_systems(PreStartup, || {})
                    .add_systems(
                        Startup,
                        (
                            || {},
                            |mut context: ResMut<CrosstermContext>,
                             _cell: Res<bevy_ratatui::MouseCell>,
                             mut exit: MessageWriter<AppExit>|
                             -> Result {
                                // The plugin's startup only opens the session: no mode is on yet.
                                for mode in [Paste, Kitty, Mouse, Focus] {
                                    assert!(!context.mode_enabled(mode), "{mode:?} on in Startup");
                                }
                                context.draw(|frame| frame.render_widget("hello", frame.area()))?;
                                exit.write_default();
                                Ok(())
                            },
                        ),
                    )
                    // All requested modes come on in the session's first update, before its poll.
                    .add_systems(
                        PreUpdate,
                        (|context: Res<CrosstermContext>| {
                            for mode in [Paste, Kitty, Mouse, Focus] {
                                assert!(context.mode_enabled(mode), "{mode:?} off at poll");
                            }
                        })
                        .after(InputSet::Pre)
                        .before(InputSet::EmitCrossterm),
                    )
                    .run();
            }
            "startup_kitty" => {
                let mut app = App::new();
                app.add_plugins((MinimalPlugins, plugins(false, false)));
                strict_startup(&mut app, false);
                app.add_systems(Startup, |context: Res<CrosstermContext>| {
                    assert!(context.enable_mode(Kitty).expect("kitty"));
                });
                app.finish();
                app.update();
                assert!(waits_for_release(&mut app), "Kitty from Startup not seen");
                let context = app.world().resource::<CrosstermContext>();
                assert!(context.mode_enabled(Focus));
            }
            "forwarding" | "forwarding_panic" => forwarding(scenario == "forwarding_panic"),
            "paste" => paste(),
            "mouse_sessions" => mouse_sessions(),
            "key_sessions" => key_sessions(),
            "capture_retry" => {
                // Stdout is a non-blocking second terminal: the driver fills it, so enabling capture fails,
                // without a panic, and is rolled back; focus, behind those stuck bytes, adds none.
                let mut app = App::new();
                app.add_plugins((MinimalPlugins, TerminalMousePlugin))
                    .insert_resource(CrosstermContext::init().expect("a context"));
                app.finish();
                let captured = |app: &App| {
                    app.world()
                        .resource::<CrosstermContext>()
                        .mode_enabled(Mouse)
                };
                handshake("<FILL>");
                app.update();
                assert!(!captured(&app), "captured into a full pipe");
                assert_eq!(failed(&mut app), [Mouse, Focus]);
                handshake("<DRAIN>");
                // Send the stuck bytes, so capture fails next: rolled back once, then refused
                // while its own bytes are stuck. Without that refusal, 80 bytes per update
                // overflow stdout's 1024-byte buffer on the 13th, which drops a rollback.
                std::io::stdout().flush().expect("a drained pipe");
                handshake("<FILL>");
                for _ in 0..15 {
                    app.update();
                    assert_eq!(failed(&mut app), [], "reported again in the session");
                }
                assert!(!captured(&app), "captured into a full pipe");
                handshake("<DRAIN>");
                app.update();
                assert!(captured(&app), "capture not retried");
                assert_eq!(failed(&mut app), []);
                // Focus is retried too: on a session with capture on, it fails, then comes on.
                rotate(&mut app).enable_mode(Mouse).expect("mouse");
                let focus = |app: &App| {
                    app.world()
                        .resource::<CrosstermContext>()
                        .mode_enabled(Focus)
                };
                handshake("<FILL>");
                app.update();
                assert!(!focus(&app), "focus into a full pipe");
                assert_eq!(failed(&mut app), [Focus], "not reported in a new session");
                handshake("<DRAIN>");
                // The driver checks that the failed enable was rolled back before this retry.
                std::io::stdout().flush().expect("a drained pipe");
                handshake("<ROLLED-BACK>");
                app.update();
                assert!(focus(&app), "focus not retried");
                // Teardown into a full pipe tries every step: raw mode is restored at once.
                handshake("<FILL>");
                drop(app);
                handshake("<DRAIN>");
            }
            "modes_retry" => {
                // The same for the session modes. In the first, which the plugin creates, paste
                // goes on and the pipe fills while Kitty is probed, so Kitty is rolled back,
                // reported once, then retried without another probe.
                let mut app = App::new();
                app.add_plugins((MinimalPlugins, plugins(true, false)));
                app.finish();
                let kitty = |app: &App| {
                    app.world()
                        .resource::<CrosstermContext>()
                        .mode_enabled(Kitty)
                };
                // Kitty turned on by a retry, within the same session, must reach the key
                // forwarder at once: a key pressed next waits for its release.
                eprint!("<FILL-AT-QUERY>");
                app.update();
                assert!(!kitty(&app), "Kitty into a full pipe");
                assert_eq!(failed(&mut app), [Kitty, Focus], "Kitty push not reported");
                app.update();
                assert_eq!(failed(&mut app), []);
                handshake("<DRAIN>");
                app.update();
                assert!(kitty(&app), "Kitty not retried");
                assert!(waits_for_release(&mut app), "Kitty retried but keys timed");
                // In the second, which the app starts, paste fails and is rolled back, and Kitty
                // is refused behind it; both are retried.
                rotate(&mut app);
                handshake("<FILL>");
                app.update();
                assert!(!kitty(&app), "Kitty into a full pipe");
                assert_eq!(failed(&mut app), [Paste, Focus], "Kitty reported unprobed");
                handshake("<DRAIN>");
                app.update();
                assert!(kitty(&app), "Kitty not retried");
                assert!(waits_for_release(&mut app), "Kitty retried but keys timed");
                // In the third, with paste already on, the probe itself cannot be written, so it
                // is retried.
                rotate(&mut app).enable_mode(Paste).expect("paste");
                handshake("<FILL>");
                app.update();
                assert!(!kitty(&app), "Kitty into a full pipe");
                assert_eq!(failed(&mut app), [Focus], "an unwritten probe reported");
                handshake("<DRAIN>");
                app.update();
                assert!(kitty(&app), "Kitty probe not retried");
                assert!(waits_for_release(&mut app), "Kitty retried but keys timed");
            }
            "silent" => {
                // A terminal that never answers the Kitty probe: it costs one timeout, startup goes
                // on without Kitty, the failed probe is reported once and not repeated.
                let mut app = App::new();
                app.add_plugins((MinimalPlugins, plugins(true, false)));
                app.finish();
                app.update();
                assert_eq!(failed(&mut app), [Kitty], "a failed probe not reported");
                for _ in 0..2 {
                    app.update();
                    assert_eq!(failed(&mut app), [], "a failed probe reported again");
                }
                let context = app.world().resource::<CrosstermContext>();
                assert!(!context.mode_enabled(Kitty));
                // Unsupported, not an error, and not probed again (that would wait again).
                assert!(!context.enable_mode(Kitty).expect("no probe"));
                assert!(
                    !waits_for_release(&mut app),
                    "a live session without Kitty waited"
                );
            }
            "suspend" => {
                use bevy_ratatui::{RatatuiContext, crossterm::event};

                /// What each update's draw returned, and how often it rendered.
                #[derive(Resource, Default)]
                struct Drawn(Vec<&'static str>, usize);
                let mut app = App::new();
                app.add_plugins((MinimalPlugins, plugins(false, false)))
                    .init_resource::<Drawn>()
                    // No run condition: it runs, and goes on after `draw`, while suspended.
                    .add_systems(
                        Update,
                        |mut context: RatatuiContext, mut drawn: ResMut<Drawn>| {
                            let mut renders = 0;
                            let result = context.draw(|frame| {
                                renders += 1;
                                frame.render_widget("same", frame.area());
                            });
                            let result = match result {
                                Ok(Some(_)) => "frame",
                                Ok(None) => "suspended",
                                Err(_) => "error",
                            };
                            drawn.0.push(result);
                            drawn.1 += renders;
                        },
                    )
                    // The same text as each later session draws: a reused buffer would not.
                    .add_systems(Startup, |mut context: ResMut<CrosstermContext>| -> Result {
                        context.draw(|frame| frame.render_widget("same", frame.area()))?;
                        Ok(context.suspend()?)
                    })
                    .add_systems(PostStartup, || {
                        snapshot();
                        pending();
                    });
                app.finish();
                app.update();
                let drawn = |app: &App| {
                    let drawn = app.world().resource::<Drawn>();
                    (drawn.0.clone(), drawn.1)
                };
                assert_eq!(drawn(&app), (vec!["suspended"], 0), "drew while suspended");
                assert_eq!(keys(&mut app), [], "polled while suspended");
                // No context resource at all: normal completion, no keys; `x\n` stays on `/dev/tty`
                // for the program we suspended for, then a fresh key arrives after resume.
                let mut context = app
                    .world_mut()
                    .remove_resource::<CrosstermContext>()
                    .expect("context");
                app.update();
                assert_eq!(keys(&mut app), [], "polled without a context");
                take_pending();
                context.resume().expect("resumed");
                app.insert_resource(context);
                eprint!("<SEND-KEY>");
                assert!(event::poll(std::time::Duration::from_secs(5)).expect("driver key"));
                app.update();
                assert_eq!(
                    keys(&mut app),
                    [event::KeyCode::Char('y')],
                    "a resumed context is polled"
                );
                assert_eq!(drawn(&app), (vec!["suspended", "error", "frame"], 1));
                // A caught panic ends the session while its context is still installed; the hook
                // restores cooked mode, so reading `!` leaves `x\n` queued on `/dev/tty`.
                #[cfg(panic = "unwind")]
                {
                    let _ = thread::spawn(|| panic!("caught panic")).join();
                    pending();
                    app.update();
                    assert_eq!(keys(&mut app), [], "polled an ended session");
                    take_pending();
                    let mut context = app.world_mut().resource_mut::<CrosstermContext>();
                    context.resume().expect("resumed after the panic");
                    app.update();
                    let after = vec!["suspended", "error", "frame", "error", "frame"];
                    assert_eq!(drawn(&app), (after, 2), "no frame after the panic");
                }
                eprint!("<UNWIND:{}>", cfg!(panic = "unwind"));
            }
            "stale" => {
                let mut old = CrosstermContext::init().expect("first context");
                if CrosstermContext::init().is_err() {
                    eprint!("<REFUSED>");
                }
                assert!(!old.mode_enabled(Paste));
                assert!(old.enable_mode(Paste).expect("paste"));
                assert!(old.mode_enabled(Paste));
                assert!(old.enable_mode(Paste).expect("already enabled"));
                assert!(old.enable_mode(Kitty).expect("kitty"));
                assert!(old.mode_enabled(Kitty));
                old.enable_mode(Mouse).expect("mouse");
                assert!(old.mode_enabled(Mouse));
                old.draw(|frame| frame.render_widget("first", frame.area()))
                    .expect("drawn");
                // Only a caught panic leaves a context whose session has already ended.
                let _ = thread::spawn(|| panic!("caught panic")).join();
                assert!(!old.mode_enabled(Kitty));
                assert!(old.enable_mode(Focus).is_err());
                assert!(!old.mode_enabled(Mouse));
                let new = CrosstermContext::init().expect("resumed context");
                // A revoked context that fails to resume stays revoked: its draw below still fails.
                assert!(old.resume().is_err(), "resumed over an active session");
                assert!(old.enable_mode(Paste).is_err());
                eprint!("<STALE-PASTE>");
                new.enable_mode(Paste).expect("resumed paste");
                assert!(new.enable_mode(Kitty).expect("kitty resumed"));
                new.enable_mode(Mouse).expect("mouse resumed");
                // `TerminalKeysPlugin` starts on a context that cannot report focus, the neutral
                // draw refuses it without rendering, and the app then drops that stale context.
                let mut app = App::new();
                app.insert_resource(old)
                    .add_plugins(TerminalKeysPlugin)
                    .add_systems(Update, |mut context: bevy_ratatui::RatatuiContext| {
                        let drawn = context.draw(|_| panic!("drew with a stale context"));
                        assert!(drawn.is_err(), "a stale context drew");
                    })
                    .finish();
                app.update();
                drop(app);
                eprint!("<STALE-DROPPED>");
                assert!(new.mode_enabled(Kitty));
            }
            "stale_write" => {
                // A caught panic ends the session mid-render: the old context then writes nothing.
                use bevy::ecs::system::RunSystemOnce;
                use bevy_ratatui::RatatuiContext;
                // A live frame hides the cursor, so Ratatui's own `Drop` will try to show it.
                let mut live = CrosstermContext::init().expect("a context");
                live.draw(|_| {}).expect("drawn");
                let mut world = World::new();
                world.insert_resource(live);
                let draw = |first| {
                    move |mut context: RatatuiContext| {
                        let drawn = context.draw(|frame| {
                            if first {
                                // The join's error is the intended panic.
                                let _ = thread::spawn(|| panic!("caught panic")).join();
                                eprint!("<STALE-BEGIN>");
                            }
                            frame.render_widget("mid-render", frame.area());
                        });
                        drawn.is_err()
                    }
                };
                let mut refused = vec![world.run_system_once(draw(true)).expect("ran")];
                refused.push(world.run_system_once(draw(false)).expect("ran"));
                let mut old = world.remove_resource::<CrosstermContext>().expect("stale");
                let stale = |old: &mut CrosstermContext, refused: &mut Vec<bool>| {
                    let drawn = old.draw(|_| panic!("rendered for a stale context"));
                    refused.push(drawn.is_err());
                    refused.push(old.frame_buffer().is_err());
                    refused.push(old.present_buffer(Some(default())).is_err());
                    refused.push(old.size().is_err());
                    refused.push(old.window_size().is_err());
                    refused.push(old.enable_mode(Focus).is_err());
                };
                stale(&mut old, &mut refused);
                std::io::stdout().flush().expect("flushed");
                eprint!("<STALE-END>");
                // The same again, and its `Drop`, with a replacement session live and in paste mode.
                let new = CrosstermContext::init().expect("a replacement session");
                new.enable_mode(Paste).expect("paste");
                eprint!("<NEW-BEGIN>");
                stale(&mut old, &mut refused);
                drop(old);
                std::io::stdout().flush().expect("flushed");
                eprint!("<NEW-END>");
                drop(new);
                assert_eq!(refused, [true; 14], "a stale call reported success");
            }
            #[cfg(target_os = "linux")]
            "lock_order" => {
                // A thread panics holding stdout's lock while a draw waits for it: its hook still
                // restores, and the draw fails. A draw locking the session first would hang here.
                use std::sync::atomic::{AtomicBool, Ordering};
                let mut context = CrosstermContext::init().expect("a context");
                let (barrier, rendered) = (Barrier::new(2), AtomicBool::new(false));
                let task = std::fs::read_link("/proc/thread-self").expect("the drawer's task");
                let stat = std::path::Path::new("/proc").join(task).join("stat");
                std::fs::read_to_string(&stat).expect("the drawer's stat is readable");
                thread::scope(|scope| {
                    let holder = scope.spawn(|| {
                        let _out = std::io::stdout().lock();
                        barrier.wait();
                        while !rendered.load(Ordering::Acquire) {
                            thread::yield_now();
                        }
                        // Past its render, the drawer sleeps only on stdout's lock: wait for that.
                        while !std::fs::read_to_string(&stat)
                            .expect("the drawer's stat")
                            .contains(") S ")
                        {
                            thread::yield_now();
                        }
                        panic!("panic holding stdout");
                    });
                    barrier.wait();
                    let drawn = context.draw(|_| rendered.store(true, Ordering::Release));
                    assert!(drawn.is_err(), "drew into an ended session");
                    holder.join().expect_err("the intended panic");
                });
            }
            "dispatch_panic" => {
                // The driver's reply to the Kitty probe underflows crossterm's parser while
                // stdout is held: the hook still restores, and nothing is written after.
                let context = CrosstermContext::init().expect("a context");
                unreachable!("no panic: {:?}", context.enable_mode(Kitty));
            }
            "startup_paste" => {
                // The plugin's session gets its modes in its first update, not at startup: into a
                // full stdout paste is reported, the context kept, and paste on once it drains.
                let mut app = App::new();
                app.add_plugins((
                    MinimalPlugins,
                    plugins(false, false).disable::<TerminalKeysPlugin>(),
                ))
                .add_systems(PostStartup, || handshake("<FILL>"));
                app.finish();
                app.update();
                let mut failed = app
                    .world_mut()
                    .resource_mut::<Messages<TerminalModeFailed>>();
                let failed: Vec<_> = failed.drain().map(|f| (f.mode, f.error.kind())).collect();
                assert_eq!(failed, [(Paste, std::io::ErrorKind::WouldBlock)]);
                let context = app.world().resource::<CrosstermContext>();
                assert!(context.is_active() && !context.mode_enabled(Paste));
                handshake("<DRAIN>");
                std::io::stdout().flush().expect("a drained pipe");
                app.update();
                let context = app.world().resource::<CrosstermContext>();
                assert!(context.mode_enabled(Paste), "paste not retried");
            }
            "redirected" => {
                // Stdout is a file: refused before any I/O or hook, so the file stays empty and
                // `run`'s hook, the sentinel, stays installed.
                let sentinel = panic::take_hook();
                let address = &raw const *sentinel;
                panic::set_hook(sentinel);
                let err = CrosstermContext::init().expect_err("stdout is a file");
                let hook = panic::take_hook();
                assert!(std::ptr::addr_eq(&raw const *hook, address));
                panic::set_hook(hook);
                assert!(err.to_string().contains("stdout"), "{err}");
                snapshot();
            }
            "both_backends" => {
                // The terminal plugin beside a windowed context, both of each, then the windowed
                // plugin beside a terminal context: each setup refused, creating no context.
                #[cfg(feature = "windowed")]
                for case in 0..3 {
                    use {bevy_ratatui::*, std::sync::Mutex};
                    static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
                    let mut app = App::new();
                    app.add_plugins(MinimalPlugins)
                        .set_error_handler(|e, _| SEEN.lock().expect("seen").push(e.to_string()));
                    if case < 2 {
                        app.add_plugins(TerminalContextPlugin::default())
                            .insert_resource(WindowedContext::init().expect("a windowed context"));
                    }
                    if case > 0 {
                        app.add_plugins(WindowedContextPlugin)
                            .insert_resource(CrosstermContext::init().expect("a context"));
                    }
                    app.update();
                    let errors = std::mem::take(&mut *SEEN.lock().expect("seen"));
                    let refused = errors.iter().filter(|e| e.contains("backends")).count();
                    assert_eq!(refused, 1 + usize::from(case == 1), "{errors:?}");
                    let world = app.world();
                    assert_eq!(world.contains_resource::<CrosstermContext>(), case > 0);
                    assert_eq!(world.contains_resource::<WindowedContext>(), case < 2);
                    if case == 0 {
                        snapshot(); // The driver's check: no session, so termios unchanged.
                    }
                }
            }
            "rollback" => {
                // Stdout is a full second terminal: init fails writing `EnterAlternateScreen`;
                // failing the same way a second time proves `ACTIVE` did not latch.
                handshake("<FILL>");
                for _ in 0..2 {
                    let err = CrosstermContext::init().expect_err("full stdout must fail");
                    let kind = err
                        .downcast_ref::<std::io::Error>()
                        .map(std::io::Error::kind);
                    assert_eq!(kind, Some(std::io::ErrorKind::WouldBlock), "{err}");
                    assert!(
                        !bevy_ratatui::crossterm::terminal::is_raw_mode_enabled()
                            .expect("raw mode query"),
                        "raw mode leaked after failed init"
                    );
                    snapshot();
                }
            }
            "race" => {
                for _ in 0..20 {
                    let context = CrosstermContext::init().expect("a context");
                    let barrier = Barrier::new(2);
                    thread::scope(|scope| {
                        let worker = scope.spawn(|| {
                            barrier.wait();
                            panic!("racing panic");
                        });
                        barrier.wait();
                        drop(context);
                        let _ = worker.join();
                    });
                }
            }
            "invalid_frame_cursor" => {
                let mut context = CrosstermContext::init().expect("session");
                let err = context
                    .draw(|f| f.set_cursor_position((u16::MAX, 0)))
                    .map(drop)
                    .expect_err("invalid cursor");
                assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
                assert!(context.frame_buffer().expect("compose").is_some());
                let err = context
                    .present_buffer(Some((0, u16::MAX).into()))
                    .expect_err("invalid composed cursor");
                assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
                assert!(context.is_active());
                context
                    .draw(|f| f.render_widget("valid", f.area()))
                    .expect("valid draw");
            }
            "borrow_raw_mode" => {
                use bevy_ratatui::crossterm::terminal;
                terminal::enable_raw_mode().expect("caller raw");
                snapshot();
                let mut context = CrosstermContext::init().expect("borrow raw");
                context.enable_mode(Paste).expect("paste");
                context.suspend().expect("suspend");
                assert!(terminal::is_raw_mode_enabled().expect("raw after suspend"));
                snapshot();
                context.resume().expect("resume");
                drop(context);
                assert!(terminal::is_raw_mode_enabled().expect("raw after drop"));
                snapshot();
                terminal::disable_raw_mode().expect("caller release");
                snapshot();
            }
            _ => panic!("unknown scenario {scenario}"),
        }
    }

    fn paste() {
        use bevy_ratatui::{
            crossterm::event,
            event::{KeyMessage, PasteMessage},
        };
        use std::time::Duration;

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, plugins(false, true)));
        app.finish();
        app.update();
        // A session the app resumes by hand gets paste, capture and focus before its first poll:
        // the driver pastes on that first update, after `InputSet::Pre` and before the poll.
        rotate(&mut app);
        app.add_systems(
            PreUpdate,
            (|context: Res<CrosstermContext>| {
                assert!(context.mode_enabled(Mouse), "capture off at the poll");
                assert!(context.mode_enabled(Focus), "focus off at the poll");
                eprint!("<SEND-PASTE>");
                assert!(event::poll(Duration::from_secs(5)).expect("driver input"));
            })
            .run_if(bevy::ecs::schedule::common_conditions::run_once)
            .after(InputSet::Pre)
            .before(InputSet::EmitCrossterm),
        );
        app.update();
        let world = app.world_mut();
        assert_eq!(
            world.resource_mut::<Messages<KeyMessage>>().drain().count(),
            0
        );
        let pastes: Vec<_> = world
            .resource_mut::<Messages<PasteMessage>>()
            .drain()
            .collect();
        assert_eq!(pastes, [PasteMessage("héllo\nworld".into())]);
    }

    fn forwarding(panic_after_input: bool) {
        use bevy::input::keyboard::Key;
        use bevy_ratatui::crossterm::event;
        use std::time::{Duration, Instant};

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, plugins(true, false)));
        app.finish();
        app.update();
        assert!(waits_for_release(&mut app), "no Kitty for forwarding");
        let context = app.world().resource::<CrosstermContext>();
        assert!(context.mode_enabled(Focus));
        assert!(context.enable_mode(Focus).expect("already enabled"));

        // The driver writes a, focus lost, b, focus gained, c. Each focus change ends a poll
        // batch, so phases never merge into one update.
        eprint!("<SEND-KEYS>");
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut phase = |what: &str, done: fn(&ButtonInput<KeyCode>, &ButtonInput<Key>) -> bool| {
            while !done(app.world().resource(), app.world().resource()) {
                assert!(Instant::now() < deadline, "timed out waiting for {what}");
                event::poll(Duration::from_millis(10)).expect("driver input");
                app.update();
            }
        };
        phase("focus loss to clear a", |keys, logical| {
            keys.just_released(KeyCode::KeyA)
                && keys.get_pressed().count() == 0
                && logical.get_pressed().count() == 0
        });
        phase("b without c", |keys, _| {
            keys.pressed(KeyCode::KeyB) && !keys.pressed(KeyCode::KeyC)
        });
        phase("b and c", |keys, _| {
            keys.all_pressed([KeyCode::KeyB, KeyCode::KeyC])
        });
        if panic_after_input {
            panic!("panic with focus reporting enabled");
        }
    }

    /// Capture follows every session while `TerminalMousePlugin` is added: suspended and resumed,
    /// replaced, or ended by a caught panic, which must also release what that session held.
    fn mouse_sessions() {
        use bevy::input::mouse::MouseButton;
        use bevy_ratatui::{
            MouseCell,
            crossterm::event::{KeyModifiers, MouseButton::Left, MouseEvent, MouseEventKind},
            event::MouseMessage,
        };

        // The mouse plugin first: plugin order does not matter. Without key forwarding, so the
        // mouse plugin alone must turn focus reporting on for each session.
        let mut app = App::new();
        app.add_plugins((
            TerminalMousePlugin,
            MinimalPlugins,
            plugins(false, false).disable::<TerminalKeysPlugin>(),
        ));
        app.finish();
        let captured = |app: &App| {
            app.world()
                .resource::<CrosstermContext>()
                .mode_enabled(Mouse)
        };
        let cell = |app: &App| app.world().resource::<MouseCell>().0;
        let left = |app: &App| app.world().resource::<ButtonInput<MouseButton>>().clone();
        // A press and a drag off its cell in one poll: the drag is staged for the next update, so
        // a session change must drop it rather than replay it into the next session.
        let press = |app: &mut App| {
            for (kind, column) in [
                (MouseEventKind::Down(Left), 3),
                (MouseEventKind::Drag(Left), 5),
            ] {
                app.world_mut().write_message(MouseMessage(MouseEvent {
                    kind,
                    column,
                    row: 4,
                    modifiers: KeyModifiers::NONE,
                }));
            }
            app.update();
            assert!(left(app).pressed(MouseButton::Left) && cell(app).is_some());
        };
        // A press then motion in a burst over the staging limit: shown at the press's cell, the
        // final cell left pending for the next update, which a session change must override.
        let burst = |app: &mut App| {
            let kinds =
                std::iter::once(MouseEventKind::Down(Left)).chain([MouseEventKind::Drag(Left); 33]);
            for (kind, column) in kinds.zip(3..) {
                app.world_mut().write_message(MouseMessage(MouseEvent {
                    kind,
                    column,
                    row: 4,
                    modifiers: KeyModifiers::NONE,
                }));
            }
            app.update();
            let at = cell(app).map(|p| p.x);
            assert!(
                left(app).pressed(MouseButton::Left) && at == Some(3),
                "burst: cell {at:?}"
            );
        };
        let released = |app: &App, what: &str| {
            let left = left(app);
            assert!(
                left.just_released(MouseButton::Left) && !left.pressed(MouseButton::Left),
                "{what}: still held"
            );
            assert_eq!(cell(app), None, "{what}: cell kept");
        };
        let replace = |app: &mut App| {
            rotate(app);
            app.update();
            assert!(captured(app), "no capture on a new session");
        };

        app.update();
        assert!(captured(&app), "no capture on the first session");
        press(&mut app);
        // Suspended: no session, so the cell is cleared but stays, and a report already read
        // belongs to no session.
        suspend(&mut app);
        app.world_mut().write_message(MouseMessage(MouseEvent {
            kind: MouseEventKind::Down(Left),
            column: 1,
            row: 1,
            modifiers: KeyModifiers::NONE,
        }));
        app.update();
        released(&app, "suspended");
        resume(&mut app);
        app.update();
        assert!(captured(&app), "no capture on resume");
        burst(&mut app);
        replace(&mut app);
        released(&app, "replaced");
        app.update();
        assert_eq!(cell(&app), None, "replaced: a pending cell came back");
        // A caught panic ends the session but leaves its context installed.
        eprint!("<UNWIND:{}>", cfg!(panic = "unwind"));
        #[cfg(panic = "unwind")]
        {
            press(&mut app);
            let _ = thread::spawn(|| panic!("end the session")).join();
            app.update();
            released(&app, "ended");
        }
    }

    /// Held keys are per session: suspended, replaced, or ended by a caught panic, the old
    /// session's holds are released, and its staged keys and keys read for no session dropped. Kitty,
    /// which `TerminalContextPlugin` turns on before the session's first keys are read, keeps the
    /// new session's keys held until their release.
    fn key_sessions() {
        use bevy_ratatui::{
            crossterm::event::{
                KeyCode::Char,
                KeyEvent,
                KeyEventKind::{self, Press, Release},
                KeyModifiers,
            },
            event::KeyMessage,
        };

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, plugins(true, false)));
        app.finish();
        let send = |app: &mut App, keys: &[(char, KeyEventKind)]| {
            for &(c, kind) in keys {
                let event = KeyEvent::new_with_kind(Char(c), KeyModifiers::NONE, kind);
                app.world_mut().write_message(KeyMessage(event));
            }
        };
        let keys = |app: &App| app.world().resource::<ButtonInput<KeyCode>>().clone();
        // Kitty reports releases, so no timer releases `a`. Then `c` is tapped in one poll, so its
        // release and the press of `d` are staged.
        let hold = |app: &mut App| {
            send(app, &[('a', Press)]);
            app.update();
            send(app, &[('c', Press), ('c', Release), ('d', Press)]);
            app.update();
            let keys = keys(app);
            assert!(keys.all_pressed([KeyCode::KeyA, KeyCode::KeyC]));
            assert!(!keys.pressed(KeyCode::KeyD));
        };
        let released = |app: &App, what: &str| {
            let keys = keys(app);
            assert!(keys.just_released(KeyCode::KeyA), "{what}: a not released");
            assert_eq!(keys.get_pressed().count(), 0, "{what}: still held");
        };

        app.update();
        hold(&mut app);
        // Suspended, with a press already read: it belongs to no session.
        suspend(&mut app);
        send(&mut app, &[('b', Press)]);
        app.update();
        released(&app, "suspended");
        // Resumed by hand: Kitty is back before the first key, so no timer releases it.
        resume(&mut app);
        send(&mut app, &[('a', Press)]);
        app.update();
        app.update();
        assert!(keys(&app).pressed(KeyCode::KeyA), "no Kitty on resume");
        hold(&mut app);
        rotate(&mut app);
        app.update();
        released(&app, "replaced");
        // A caught panic ends the session but leaves its context installed.
        eprint!("<UNWIND:{}>", cfg!(panic = "unwind"));
        #[cfg(panic = "unwind")]
        {
            hold(&mut app);
            let _ = thread::spawn(|| panic!("end the session")).join();
            app.update();
            released(&app, "ended");
        }
    }

    /// Whether a plain key pressed now stays down, physically and logically, through an idle
    /// update, as it does only when born while the session reports releases; then releases it.
    fn waits_for_release(app: &mut App) -> bool {
        use bevy::input::keyboard::Key;
        use bevy_ratatui::{
            crossterm::event::{KeyCode::Char, KeyEvent, KeyEventKind, KeyModifiers},
            event::KeyMessage,
        };
        let send = |app: &mut App, kind| {
            let event = KeyEvent::new_with_kind(Char('p'), KeyModifiers::NONE, kind);
            app.world_mut().write_message(KeyMessage(event));
            app.update();
        };
        let pressed = |app: &App| {
            let physical = app.world().resource::<ButtonInput<KeyCode>>();
            let logical = app.world().resource::<ButtonInput<Key>>();
            let both = [
                physical.pressed(KeyCode::KeyP),
                logical.pressed(Key::Character("p".into())),
            ];
            assert_eq!(both[0], both[1], "the projections disagree");
            both[0]
        };
        send(app, KeyEventKind::Press);
        assert!(pressed(app), "the press was not forwarded");
        app.update();
        let held = pressed(app);
        send(app, KeyEventKind::Release);
        held
    }

    fn suspend(app: &mut App) {
        let mut context = app.world_mut().resource_mut::<CrosstermContext>();
        context.suspend().expect("suspended");
    }

    fn resume(app: &mut App) {
        let mut context = app.world_mut().resource_mut::<CrosstermContext>();
        context.resume().expect("resumed");
    }

    /// Ends the session and starts the next in the same context, with no update between.
    fn rotate(app: &mut App) -> Mut<'_, CrosstermContext> {
        suspend(app);
        resume(app);
        app.world_mut().resource_mut::<CrosstermContext>()
    }

    /// The driver answers with the one canonical line `!x\n`: once `!` is read here, `x\n` is
    /// queued on the terminal before the next update could poll it.
    fn pending() {
        use std::io::Read;
        eprint!("<PENDING>");
        let mut tty = std::fs::File::open("/dev/tty").expect("the terminal");
        tty.read_exact(&mut [0]).expect("driver line");
    }

    /// Reads `pending()`'s `x\n` directly from `/dev/tty`, as a suspended-for program would; the
    /// driver's trailing `!\n` sentinel fails immediately if an inactive update consumed it.
    fn take_pending() {
        use std::io::Read;
        eprint!("<SENTINEL>");
        let mut tty = std::fs::File::open("/dev/tty").expect("the terminal");
        let mut got = [0; 2];
        tty.read_exact(&mut got).expect("queued key");
        assert_eq!(&got, b"x\n", "inactive update consumed terminal input");
        tty.read_exact(&mut got).expect("sentinel");
        assert_eq!(&got, b"!\n", "unexpected sentinel");
    }

    /// Key codes this update read.
    fn keys(app: &mut App) -> Vec<bevy_ratatui::crossterm::event::KeyCode> {
        let mut keys = app
            .world_mut()
            .resource_mut::<Messages<bevy_ratatui::event::KeyMessage>>();
        keys.drain().map(|key| key.code).collect()
    }

    fn failed(app: &mut App) -> Vec<TerminalMode> {
        let mut failed = app
            .world_mut()
            .resource_mut::<Messages<TerminalModeFailed>>();
        failed.drain().map(|failed| failed.mode).collect()
    }

    fn plugins(kitty: bool, mouse: bool) -> PluginGroupBuilder {
        let group = TerminalPlugins.set(TerminalContextPlugin {
            enable_kitty_protocol: kitty,
        });
        if mouse {
            group.add(TerminalMousePlugin)
        } else {
            group
        }
    }

    /// Strict ambiguity detection on `PreStartup` and `Startup`, with the given deferred flushing.
    fn strict_startup(app: &mut App, auto_insert_apply_deferred: bool) {
        let settings = ScheduleBuildSettings {
            auto_insert_apply_deferred,
            ambiguity_detection: LogLevel::Error,
            ..default()
        };
        app.edit_schedule(PreStartup, |s| {
            s.set_build_settings(settings.clone());
        });
        app.edit_schedule(Startup, |s| {
            s.set_build_settings(settings.clone());
        });
    }

    fn app<M>(kitty: bool, mouse: bool, frame: impl IntoSystem<(), (), M>) {
        App::new()
            .add_plugins((MinimalPlugins, plugins(kitty, mouse)))
            .add_systems(Update, (draw, frame).chain())
            .run();
    }

    fn draw(mut context: bevy_ratatui::RatatuiContext) -> Result {
        context.draw(|frame| frame.render_widget("hello", frame.area()))?;
        Ok(())
    }

    fn snapshot() {
        handshake("<SNAP>");
    }

    /// Writes `marker` for the driver and waits for its reply.
    fn handshake(marker: &str) {
        eprint!("{marker}");
        let _ = std::io::stderr().flush();
        stdin().read_line(&mut String::new()).expect("driver reply");
    }
}
