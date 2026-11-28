//! Real pseudo-terminal lifecycle tests: `tests/pty.py` drives this binary once per scenario
//! under a PTY, answers terminal queries on the wire, and asserts exact escape bytes and termios.

fn main() {
    #[cfg(all(unix, feature = "crossterm", not(feature = "windowed")))]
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

#[cfg(all(unix, feature = "crossterm", not(feature = "windowed")))]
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
    use bevy_ratatui::{ContextSystems, RatatuiContext, RatatuiPlugins, context::ContextPlugin};

    pub fn run(scenario: &str) {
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
                let context = RatatuiContext::init().expect("a context");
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
                            |context: ResMut<RatatuiContext>,
                             mut exit: MessageWriter<AppExit>|
                             -> Result {
                                assert!(context.kitty_enabled());
                                assert!(context.mouse_enabled());
                                assert!(context.bracketed_paste_enabled());
                                draw(context)?;
                                exit.write_default();
                                Ok(())
                            },
                        ),
                    )
                    .run();
            }
            "startup_kitty" => {
                use bevy_ratatui::translation::{Capability, Detected};

                let mut app = App::new();
                app.add_plugins((MinimalPlugins, plugins(false, false)));
                strict_startup(&mut app, false);
                app.add_systems(Startup, |context: Res<RatatuiContext>| {
                    assert!(context.enable_kitty_protocol().expect("kitty"));
                });
                app.update();
                assert_eq!(
                    app.world().resource::<Detected>().0,
                    Capability::KEY_RELEASE
                );
                let context = app.world().resource::<RatatuiContext>();
                assert!(context.focus_reporting_enabled());
            }
            "forwarding" | "forwarding_panic" => forwarding(scenario == "forwarding_panic"),
            "kitty_paste" => kitty_paste(),
            "focus_unavailable" => {
                let context = RatatuiContext::init().expect("a context");
                RatatuiContext::restore().expect("restored");
                assert!(context.enable_focus_reporting().is_err());
                App::new()
                    .insert_resource(context)
                    .add_plugins(bevy_ratatui::translation::TranslationPlugin)
                    .update();
            }
            "direct" => {
                let mut context = RatatuiContext::init().expect("a context");
                if RatatuiContext::init().is_err() {
                    eprint!("<REFUSED>");
                }
                context
                    .draw(|frame| frame.render_widget("direct", frame.area()))
                    .expect("drawn");
                drop(context);
                RatatuiContext::restore().expect("nothing left to restore");
            }
            "resume" => {
                let mut old = RatatuiContext::init().expect("first context");
                assert!(old.enable_kitty_protocol().expect("kitty"));
                assert!(old.kitty_enabled());
                old.enable_mouse_capture().expect("mouse");
                assert!(old.mouse_enabled());
                old.enable_bracketed_paste().expect("paste");
                assert!(old.bracketed_paste_enabled());
                old.draw(|frame| frame.render_widget("first", frame.area()))
                    .expect("drawn");
                RatatuiContext::restore().expect("restored");
                RatatuiContext::restore().expect("second restore is no-op");
                assert!(!old.kitty_enabled());
                assert!(!old.mouse_enabled());
                assert!(!old.bracketed_paste_enabled());
                let new = RatatuiContext::init().expect("resumed context");
                assert!(new.enable_kitty_protocol().expect("kitty resumed"));
                new.enable_mouse_capture().expect("mouse resumed");
                new.enable_bracketed_paste().expect("paste resumed");
                drop(old);
                eprint!("<STALE-DROPPED>");
                drop(new);
            }
            "rollback" => {
                // With the PTY as controlling terminal and stdout a closed pipe,
                // both attempts must get past sizing and raw mode and fail writing
                // `EnterAlternateScreen` with `BrokenPipe`. The second attempt also
                // proves `ACTIVE` did not latch.
                for _ in 0..2 {
                    let err = RatatuiContext::init().expect_err("broken stdout must fail");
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
                    let context = RatatuiContext::init().expect("a context");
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

    fn forwarding(panic_after_input: bool) {
        use bevy::input::keyboard::Key;
        use bevy_ratatui::{
            crossterm::event,
            translation::{Capability, Detected},
        };
        use std::time::{Duration, Instant};

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, plugins(true, false)));
        app.update();
        assert_eq!(
            app.world().resource::<Detected>().0,
            Capability::KEY_RELEASE
        );
        let context = app.world().resource::<RatatuiContext>();
        assert!(context.focus_reporting_enabled());
        context.enable_focus_reporting().expect("already enabled");

        // The driver writes a, focus lost, b, focus gained, c, which may arrive in
        // several reads. Each focus change ends a poll batch, so phases never merge
        // into one update, though a phase split across reads may take several.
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

    fn kitty_paste() {
        use bevy::input::keyboard::{Key, KeyboardInput};
        use bevy_ratatui::{
            crossterm::event,
            event::PasteMessage,
            translation::{Capability, Detected},
        };
        use std::time::{Duration, Instant};

        #[derive(Resource, Default)]
        struct Pasted {
            texts: Vec<String>,
            key_events: usize,
        }

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, plugins(true, false)))
            .init_resource::<Pasted>()
            .add_systems(
                Update,
                |mut reader: MessageReader<PasteMessage>,
                 mut keys: MessageReader<KeyboardInput>,
                 mut pasted: ResMut<Pasted>| {
                    for msg in reader.read() {
                        pasted.texts.push(msg.0.clone());
                    }
                    pasted.key_events += keys.read().count();
                },
            );
        app.update();
        assert_eq!(
            app.world().resource::<Detected>().0,
            Capability::KEY_RELEASE
        );
        assert!(
            app.world()
                .resource::<RatatuiContext>()
                .bracketed_paste_enabled()
        );

        eprint!("<SEND-PASTE>");
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.world().resource::<Pasted>().texts.is_empty() {
            assert!(Instant::now() < deadline, "timed out waiting for paste");
            event::poll(Duration::from_millis(10)).expect("driver input");
            app.update();
        }
        assert_eq!(app.world().resource::<Pasted>().texts, ["hello world"]);
        assert_eq!(
            app.world().resource::<Pasted>().key_events,
            0,
            "bracketed paste leaked KeyboardInput messages"
        );
        assert_eq!(
            app.world()
                .resource::<ButtonInput<KeyCode>>()
                .get_pressed()
                .count(),
            0,
            "bracketed paste leaked held physical keys"
        );
        assert_eq!(
            app.world()
                .resource::<ButtonInput<Key>>()
                .get_pressed()
                .count(),
            0,
            "bracketed paste leaked held logical keys"
        );
    }

    fn plugins(kitty: bool, mouse: bool) -> PluginGroupBuilder {
        RatatuiPlugins.set(ContextPlugin {
            enable_kitty_protocol: kitty,
            enable_mouse_capture: mouse,
            ..default()
        })
    }

    /// Enforces strict ambiguity detection on `PreStartup` and `Startup`, and configures
    /// automatic deferred command flushing.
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

    fn draw(mut context: ResMut<RatatuiContext>) -> Result {
        context.draw(|frame| frame.render_widget("hello", frame.area()))?;
        Ok(())
    }

    fn snapshot() {
        eprint!("<SNAP>");
        let _ = std::io::stderr().flush();
        stdin().read_line(&mut String::new()).expect("driver reply");
    }
}
