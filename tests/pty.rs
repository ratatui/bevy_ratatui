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
        alloc::{GlobalAlloc, Layout, System},
        io::{Write, stdin},
        panic, process,
        sync::{
            Barrier,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
    };

    use bevy::{
        app::PluginGroupBuilder,
        ecs::schedule::{LogLevel, ScheduleBuildSettings},
        prelude::*,
    };
    use bevy_ratatui::{
        ContextSystems, CrosstermContext, TerminalPlugins, context::TerminalContextPlugin,
        translation::TranslationPlugin,
    };

    fn report(phase: &str) {
        // Inherit stdin (the live slave), even when stdout is the rollback test's broken pipe.
        let status = process::Command::new(std::env::var_os("PTY_PYTHON").expect("driver python"))
            .args([concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pty.py"), phase])
            .status();
        if !status.is_ok_and(|s| s.success()) {
            process::exit(1);
        }
    }

    /// Bytes currently allocated, for the `stale_leak` scenario.
    static LIVE: AtomicUsize = AtomicUsize::new(0);

    struct Counting;

    // SAFETY: defers to `System`, only counting the bytes of each layout.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            LIVE.fetch_add(layout.size(), Ordering::Relaxed);
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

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
                finish(&mut app);
                app.update();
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
                             mut exit: MessageWriter<AppExit>|
                             -> Result {
                                assert!(context.kitty_enabled());
                                assert!(context.mouse_enabled());
                                context.draw(|frame| frame.render_widget("hello", frame.area()))?;
                                exit.write_default();
                                Ok(())
                            },
                        ),
                    )
                    .run();
            }
            "startup_kitty" => {
                use bevy_ratatui::translation::Detected;

                let mut app = App::new();
                app.add_plugins((MinimalPlugins, plugins(false, false)));
                strict_startup(&mut app, false);
                app.add_systems(Startup, |context: Res<CrosstermContext>| {
                    assert!(context.enable_kitty_protocol().expect("kitty"));
                });
                finish(&mut app);
                app.update();
                assert!(app.world().resource::<Detected>().key_release);
                let context = app.world().resource::<CrosstermContext>();
                assert!(context.focus_reporting_enabled());
            }
            "forwarding" | "forwarding_panic" => forwarding(scenario == "forwarding_panic"),
            "paste" => paste(),
            "mouse_cell" => {
                use bevy::input::mouse::MouseButton;
                use bevy_ratatui::{
                    MouseCell,
                    crossterm::event::{
                        KeyModifiers, MouseButton::Left, MouseEvent, MouseEventKind,
                    },
                    event::MouseMessage,
                };

                // With `TerminalPlugins` added first, `MouseCell` exists exactly while the mouse is
                // captured, and nothing of a session's mouse state outlives it.
                let mut app = App::new();
                app.add_plugins((plugins(false, true), MinimalPlugins));
                finish(&mut app);
                app.world_mut().write_message(MouseMessage(MouseEvent {
                    kind: MouseEventKind::Down(Left),
                    column: 3,
                    row: 4,
                    modifiers: KeyModifiers::NONE,
                }));
                app.update();
                let cell = |app: &App| app.world().get_resource::<MouseCell>().copied();
                let left = |app: &App| {
                    let buttons = app.world().resource::<ButtonInput<MouseButton>>();
                    buttons.pressed(MouseButton::Left)
                };
                assert!(cell(&app).is_some_and(|cell| cell.0.is_some()) && left(&app));
                let replace = |app: &mut App, capture: bool| {
                    drop(app.world_mut().remove_resource::<CrosstermContext>());
                    let context = CrosstermContext::init().expect("a fresh context");
                    context.enable_focus_reporting().expect("focus");
                    if capture {
                        context.enable_mouse_capture().expect("mouse");
                    }
                    app.insert_resource(context);
                    app.update();
                };
                replace(&mut app, true);
                assert_eq!(cell(&app), Some(MouseCell(None)), "old session's cell");
                assert!(!left(&app), "old session's button still held");
                replace(&mut app, false);
                assert_eq!(cell(&app), None, "cell without capture");
                let context = app.world().resource::<CrosstermContext>();
                context.enable_mouse_capture().expect("mouse");
                app.update();
                assert!(cell(&app).is_some(), "no cell with capture");
                app.world_mut().write_message(MouseMessage(MouseEvent {
                    kind: MouseEventKind::Down(Left),
                    column: 5,
                    row: 6,
                    modifiers: KeyModifiers::NONE,
                }));
                app.update();
                assert!(left(&app));
                // A caught panic ends the session but leaves the context in the world.
                let _ = std::thread::spawn(|| panic!("end the session")).join();
                app.update();
                assert!(!left(&app), "an ended session's button still held");
                assert_eq!(cell(&app), None, "cell after the session ended");
                app.world_mut().remove_resource::<CrosstermContext>();
                app.update();
                assert!(
                    !app.world().contains_resource::<MouseCell>(),
                    "cell outlived capture"
                );
            }
            "suspend" => {
                use bevy_ratatui::{crossterm::event::KeyCode, event::KeyMessage};
                use std::io::Read;

                let mut app = App::new();
                app.add_plugins((MinimalPlugins, plugins(false, false)))
                    .add_systems(Startup, |mut commands: Commands| {
                        commands.remove_resource::<CrosstermContext>();
                    })
                    .add_systems(PostStartup, || {
                        snapshot();
                        // The driver answers with the one canonical line `!x\n`: once `!` is read
                        // here, `x\n` is queued on the terminal before this frame could poll it.
                        eprint!("<PENDING>");
                        let mut tty = std::fs::File::open("/dev/tty").expect("the terminal");
                        tty.read_exact(&mut [0]).expect("driver line");
                    });
                finish(&mut app);
                app.update();
                let mut keys = app.world_mut().resource_mut::<Messages<KeyMessage>>();
                assert_eq!(keys.drain().count(), 0, "polled without a context");
                app.insert_resource(CrosstermContext::init().expect("resumed context"));
                app.update();
                let mut keys = app.world_mut().resource_mut::<Messages<KeyMessage>>();
                let x = keys.drain().filter(|key| key.code == KeyCode::Char('x'));
                assert_eq!(x.count(), 1, "a resumed context is polled");
                // A caught panic ends the session while its context is still installed; the hook
                // restores cooked mode, so reading `!` leaves `x\n` queued.
                #[cfg(panic = "unwind")]
                {
                    let _ = thread::spawn(|| panic!("caught panic")).join();
                    eprint!("<PENDING>");
                    let mut tty = std::fs::File::open("/dev/tty").expect("the terminal");
                    tty.read_exact(&mut [0]).expect("driver line");
                    app.update();
                    let mut keys = app.world_mut().resource_mut::<Messages<KeyMessage>>();
                    assert_eq!(keys.drain().count(), 0, "polled an ended session");
                }
            }
            "stale" => {
                let mut old = CrosstermContext::init().expect("first context");
                if CrosstermContext::init().is_err() {
                    eprint!("<REFUSED>");
                }
                old.enable_bracketed_paste().expect("paste");
                old.enable_bracketed_paste().expect("already enabled");
                assert!(old.enable_kitty_protocol().expect("kitty"));
                assert!(old.kitty_enabled());
                old.enable_mouse_capture().expect("mouse");
                assert!(old.mouse_enabled());
                old.draw(|frame| frame.render_widget("first", frame.area()))
                    .expect("drawn");
                // Only a caught panic leaves a context whose session has already ended.
                let _ = thread::spawn(|| panic!("caught panic")).join();
                assert!(!old.kitty_enabled());
                assert!(old.enable_focus_reporting().is_err());
                assert!(!old.mouse_enabled());
                let new = CrosstermContext::init().expect("resumed context");
                assert!(old.enable_bracketed_paste().is_err());
                eprint!("<STALE-PASTE>");
                new.enable_bracketed_paste().expect("resumed paste");
                assert!(new.enable_kitty_protocol().expect("kitty resumed"));
                new.enable_mouse_capture().expect("mouse resumed");
                // `TranslationPlugin` starts on a context that cannot report focus, the neutral
                // draw refuses it without rendering, and the app then drops that stale context.
                let mut app = App::new();
                app.insert_resource(old)
                    .add_plugins(TranslationPlugin)
                    .add_systems(Update, |mut context: bevy_ratatui::RatatuiContext| {
                        let drawn = context.draw(|_| panic!("drew with a stale context"));
                        assert!(drawn.is_err(), "a stale context drew");
                    });
                finish(&mut app);
                app.update();
                drop(app);
                eprint!("<STALE-DROPPED>");
                assert!(new.kitty_enabled());
            }
            "stale_leak" => {
                // Every stale drop may leak the small `Terminal`, but never its cell buffers:
                // six of them must cost less than one buffer.
                let (mut before, mut buffer) = (0, 0);
                for round in 0..8 {
                    if round == 2 {
                        before = LIVE.load(Ordering::Relaxed);
                    }
                    let mut old = CrosstermContext::init().expect("a context");
                    old.draw(|frame| frame.render_widget("first", frame.area()))
                        .expect("drawn");
                    buffer = size_of_val(old.current_buffer_mut().content.as_slice());
                    let _ = thread::spawn(|| panic!("caught panic")).join();
                    drop(old);
                }
                let grown = LIVE.load(Ordering::Relaxed).saturating_sub(before);
                assert!(buffer > 0 && grown < buffer, "leaked {grown} of {buffer}");
            }
            "rollback" => {
                // Stdout is a closed pipe: init fails writing `EnterAlternateScreen`; failing the
                // same way a second time proves `ACTIVE` did not latch.
                for _ in 0..2 {
                    let err = CrosstermContext::init().expect_err("broken stdout must fail");
                    let kind = err
                        .downcast_ref::<std::io::Error>()
                        .map(std::io::Error::kind);
                    assert_eq!(kind, Some(std::io::ErrorKind::BrokenPipe), "{err}");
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
        app.add_plugins((MinimalPlugins, plugins(false, false)));
        finish(&mut app);
        app.update();
        eprint!("<SEND-PASTE>");
        assert!(event::poll(Duration::from_secs(5)).expect("driver input"));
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
        use bevy_ratatui::{crossterm::event, translation::Detected};
        use std::time::{Duration, Instant};

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, plugins(true, false)));
        finish(&mut app);
        app.update();
        assert!(app.world().resource::<Detected>().key_release);
        let cell = app.world().contains_resource::<bevy_ratatui::MouseCell>();
        assert!(!cell, "a cell without capture");
        let context = app.world().resource::<CrosstermContext>();
        assert!(context.focus_reporting_enabled());
        context.enable_focus_reporting().expect("already enabled");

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

    /// What `App::run` does before the first update, for scenarios that update by hand.
    fn finish(app: &mut App) {
        app.finish();
        app.cleanup();
    }

    fn plugins(kitty: bool, mouse: bool) -> PluginGroupBuilder {
        TerminalPlugins.set(TerminalContextPlugin {
            enable_kitty_protocol: kitty,
            enable_mouse_capture: mouse,
        })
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
        eprint!("<SNAP>");
        let _ = std::io::stderr().flush();
        stdin().read_line(&mut String::new()).expect("driver reply");
    }
}
