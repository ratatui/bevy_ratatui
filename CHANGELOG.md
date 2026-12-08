# Changelog

All notable changes to this project will be documented in this file.

## [unreleased]

## [0.15.0](https://github.com/ratatui/bevy_ratatui/compare/v0.14.0...v0.15.0) - 2026-12-08

### Added

- [**breaking**] the terminal context persists; suspend and resume its session in place ([#160](https://github.com/ratatui/bevy_ratatui/pull/160))
- [**breaking**] Bevy input for both backends, with an opt-in TerminalMousePlugin ([#146](https://github.com/ratatui/bevy_ratatui/pull/146))
- enable bracketed paste for terminal sessions ([#144](https://github.com/ratatui/bevy_ratatui/pull/144))
- [**breaking**] choose the backend by plugin group, and draw through a backend-neutral RatatuiContext ([#143](https://github.com/ratatui/bevy_ratatui/pull/143))
- [**breaking**] require backend feature, clean up manifest features, and test combinations in CI ([#128](https://github.com/ratatui/bevy_ratatui/pull/128))
- create RatatuiContext in PreStartup and keep pre-existing context ([#126](https://github.com/ratatui/bevy_ratatui/pull/126))
- [**breaking**] unify keyboard forwarding with same-frame taps and focus loss ([#16](https://github.com/ratatui/bevy_ratatui/pull/16)) ([#123](https://github.com/ratatui/bevy_ratatui/pull/123))
- *(windowed)* add WindowedCursor, the terminal cell under the mouse ([#120](https://github.com/ratatui/bevy_ratatui/pull/120))
- [**breaking**] replace soft_ratatui with bevy_terminal_ratatui in the windowed backend ([#119](https://github.com/ratatui/bevy_ratatui/pull/119))
- Add passthrough `serde` feature
- Emit bevy_input keyboard events ([#13](https://github.com/ratatui/bevy_ratatui/pull/13))
- add rest of crossterm events

### Fixed

- *(windowed)* hide the view while the texture is unmeasured ([#165](https://github.com/ratatui/bevy_ratatui/pull/165))
- *(mouse)* show a press's cell in its update even under a flushed burst ([#158](https://github.com/ratatui/bevy_ratatui/pull/158))
- *(crossterm)* restore the Windows console input mode exactly after a session ([#155](https://github.com/ratatui/bevy_ratatui/pull/155))
- read at most 1024 terminal reports per update ([#154](https://github.com/ratatui/bevy_ratatui/pull/154))
- [**breaking**] one owner decides each key hold's lifetime at its birth ([#153](https://github.com/ratatui/bevy_ratatui/pull/153))
- *(windowed)* [**breaking**] follow camera changes, fit the camera viewport, never show the starting grid ([#152](https://github.com/ratatui/bevy_ratatui/pull/152))
- [**breaking**] refuse a terminal session when stdout is not a terminal or both backends are added ([#151](https://github.com/ratatui/bevy_ratatui/pull/151))
- [**breaking**] a stale terminal context cannot write a byte ([#148](https://github.com/ratatui/bevy_ratatui/pull/148))
- write no cursor show from a stale context, and require one show per session ([#140](https://github.com/ratatui/bevy_ratatui/pull/140))
- [**breaking**] make the terminal context the session ([#137](https://github.com/ratatui/bevy_ratatui/pull/137))
- [**breaking**] keep keyboard holds independent, and drop EmulationPolicy ([#135](https://github.com/ratatui/bevy_ratatui/pull/135))
- *(windowed)* map WindowedCursor from laid-out UI view and add WindowedSystems ([#127](https://github.com/ratatui/bevy_ratatui/pull/127))
- [**breaking**] restore the terminal exactly once, in order ([#104](https://github.com/ratatui/bevy_ratatui/pull/104)) ([#122](https://github.com/ratatui/bevy_ratatui/pull/122))
- fix incorrect caching in workflows ([#96](https://github.com/ratatui/bevy_ratatui/pull/96))
- fixed workflow to work with trusted publishing
- fix for windowed crash on macos
- fixed missing backquote / backtick / tilde forwarding ([#81](https://github.com/ratatui/bevy_ratatui/pull/81))
- fixed workflows
- fixed issue when bevy/bevy_winit feature enabled

### Other

- release v0.14.0 ([#172](https://github.com/ratatui/bevy_ratatui/pull/172))
- *(deps)* update bevy_terminal_ratatui to 0.12.2 ([#171](https://github.com/ratatui/bevy_ratatui/pull/171))
- docs(readme), examples(bevy_keys): pre-0.14.0 polish ([#169](https://github.com/ratatui/bevy_ratatui/pull/169))
- *(deps)* update bevy_terminal_ratatui to 0.12.1 ([#168](https://github.com/ratatui/bevy_ratatui/pull/168))
- *(migration)* cover EventPlugin session requirement, 0.14 title, and recent windowed/input details ([#167](https://github.com/ratatui/bevy_ratatui/pull/167))
- context-owned fit latch, build-time view spawn, unified cursor guards and character lookup pipeline ([#166](https://github.com/ratatui/bevy_ratatui/pull/166))
- migration guide from 0.13, checked as doctests ([#157](https://github.com/ratatui/bevy_ratatui/pull/157))
- one camera pass, perp_dot cursor inversion, exit run condition, LIFO teardown and stricter library lints ([#164](https://github.com/ratatui/bevy_ratatui/pull/164))
- pure mouse transition, keys parsed once, session id as authority; fix mouse focus loss and fallback camera churn ([#163](https://github.com/ratatui/bevy_ratatui/pull/163))
- one source of truth for session modes, camera choice by data, collected teardown results ([#162](https://github.com/ratatui/bevy_ratatui/pull/162))
- plain mouse masks, one context-setup helper, one keyboard output path ([#161](https://github.com/ratatui/bevy_ratatui/pull/161))
- [**breaking**] one terminal-mode API: mode_enabled and enable_mode ([#156](https://github.com/ratatui/bevy_ratatui/pull/156))
- *(pty)* per-session retry checks, one termios verdict, no stale_leak ([#150](https://github.com/ratatui/bevy_ratatui/pull/150))
- gate MSRV and OS feature sets, the packaged examples, and library panics ([#149](https://github.com/ratatui/bevy_ratatui/pull/149))
- [**breaking**] one owner for terminal session modes, and a smaller input layer ([#147](https://github.com/ratatui/bevy_ratatui/pull/147))
- check restored termios from inside the PTY child, and run the PTY suite on macOS ([#138](https://github.com/ratatui/bevy_ratatui/pull/138))
- use run conditions, set_if_neq, and one session helper ([#134](https://github.com/ratatui/bevy_ratatui/pull/134))
- drop tests and examples that check upstream crates, and read input in Update ([#133](https://github.com/ratatui/bevy_ratatui/pull/133))
- trim and simplify doc comments, comments, and READMEs ([#132](https://github.com/ratatui/bevy_ratatui/pull/132))
- declare MSRV, test terminal-only builds, and run tests on macOS and Windows ([#131](https://github.com/ratatui/bevy_ratatui/pull/131))
- document single-draw rule and multi-system composition ([#129](https://github.com/ratatui/bevy_ratatui/pull/129))
- release v0.13.0 ([#113](https://github.com/ratatui/bevy_ratatui/pull/113))
- remove upcoming label from compatibility table ([#117](https://github.com/ratatui/bevy_ratatui/pull/117))
- update Bevy compatibility table ([#116](https://github.com/ratatui/bevy_ratatui/pull/116))
- upgraded to bevy 0.20.0 ([#115](https://github.com/ratatui/bevy_ratatui/pull/115))
- release v0.12.0 ([#95](https://github.com/ratatui/bevy_ratatui/pull/95))
- Update Bevy compatibility table ([#108](https://github.com/ratatui/bevy_ratatui/pull/108))
- Add a layout example and a layout stress test ([#112](https://github.com/ratatui/bevy_ratatui/pull/112))
- Fix the demo background color freezing on an early sign flip ([#111](https://github.com/ratatui/bevy_ratatui/pull/111))
- Narrow the windowed feature and drop patch-level version requirements ([#110](https://github.com/ratatui/bevy_ratatui/pull/110))
- Fix ErrorPlugin docs ([#109](https://github.com/ratatui/bevy_ratatui/pull/109))
- Don't restore the terminal in the eyre hook. ([#106](https://github.com/ratatui/bevy_ratatui/pull/106))
- Update bevy to `0.19` ([#98](https://github.com/ratatui/bevy_ratatui/pull/98))
- Add snake example
- Fix terminal input schedule ordering
- Small typo
- Delay modifier release by at least 1 tick
- Bump rand from 0.9.2 to 0.9.3 ([#94](https://github.com/ratatui/bevy_ratatui/pull/94))
- Bump bytes from 1.11.0 to 1.11.1 ([#84](https://github.com/ratatui/bevy_ratatui/pull/84))
- release v0.11.1
- remove default crossterm dependency
- Bump time from 0.3.46 to 0.3.47
- Improve performance for windowed rendering ([#89](https://github.com/ratatui/bevy_ratatui/pull/89))
- Transferred to ratatui org ([#85](https://github.com/ratatui/bevy_ratatui/pull/85))
- Migration to bevy 0.18
- Bumps dependencies for ratatui v0.30.0. ([#79](https://github.com/ratatui/bevy_ratatui/pull/79))
- release v0.10.0 ([#73](https://github.com/ratatui/bevy_ratatui/pull/73))
- migration to bevy 0.17
- release v0.9.3 ([#70](https://github.com/ratatui/bevy_ratatui/pull/70))
- Bump tracing-subscriber from 0.3.19 to 0.3.20 ([#66](https://github.com/ratatui/bevy_ratatui/pull/66))
- bump soft_ratatui ([#68](https://github.com/ratatui/bevy_ratatui/pull/68))
- release v0.10.0
- remove direct dependency on crossterm
- release v0.9.1
- new feature for toggling crossterm context
- release v0.9.0
- miscellaneous docs updates
- public facing module structure
- miscellaneous fixes for examples
- refactored for encapsulation of context type
- miscellaneous improvements and addressed comments
- rename window feature from 'soft' to 'windowed'
- integrate soft_ratatui for a windowed output mode
- release v0.8.3
- make control_c_interrupt public
- updated lock file
- release v0.9.0
- actually remove ctrl-c behavior from passthrough
- release v0.8.1
- release v0.7.2
- make ctrl+c handling optional
- cargo fmt
- cargo fix --edition
- migration to bevy 0.16
- release v0.7.1
- cleaned up README, examples
- transer ownership to cxreiff ([#39](https://github.com/ratatui/bevy_ratatui/pull/39))
- Bump the cargo-dependencies group across 1 directory with 4 updates ([#34](https://github.com/ratatui/bevy_ratatui/pull/34))
- version 0.7.0 bump ([#29](https://github.com/ratatui/bevy_ratatui/pull/29))
- Bevy 0.15 migration ([#27](https://github.com/ratatui/bevy_ratatui/pull/27))
- release v0.6.4 ([#25](https://github.com/ratatui/bevy_ratatui/pull/25))
- Bump the cargo-dependencies group across 1 directory with 3 updates ([#24](https://github.com/ratatui/bevy_ratatui/pull/24))
- release ([#22](https://github.com/ratatui/bevy_ratatui/pull/22))
- Bump ratatui from 0.28.0 to 0.28.1 in the cargo-dependencies group ([#21](https://github.com/ratatui/bevy_ratatui/pull/21))
- release ([#19](https://github.com/ratatui/bevy_ratatui/pull/19))
- Bump ratatui from 0.27.0 to 0.28.0 in the cargo-dependencies group ([#20](https://github.com/ratatui/bevy_ratatui/pull/20))
- Bump the cargo-dependencies group with 2 updates ([#18](https://github.com/ratatui/bevy_ratatui/pull/18))
- release ([#14](https://github.com/ratatui/bevy_ratatui/pull/14))
- Removed dynamic_linking feature ([#17](https://github.com/ratatui/bevy_ratatui/pull/17))
- Bump version to 0.6.0 to indicate bevy version compatibility ([#12](https://github.com/ratatui/bevy_ratatui/pull/12))
- release ([#11](https://github.com/ratatui/bevy_ratatui/pull/11))
- Migrate to Bevy 0.14 ([#10](https://github.com/ratatui/bevy_ratatui/pull/10))
- release ([#9](https://github.com/ratatui/bevy_ratatui/pull/9))
- Bump ratatui from 0.26.3 to 0.27.0 in the cargo-dependencies group ([#8](https://github.com/ratatui/bevy_ratatui/pull/8))
- release ([#7](https://github.com/ratatui/bevy_ratatui/pull/7))
- Ensure kitty setup runs after terminal setup ([#6](https://github.com/ratatui/bevy_ratatui/pull/6))
- release ([#4](https://github.com/ratatui/bevy_ratatui/pull/4))
- Move mouse to separate plugin
- Make kitty protocol configurable
- added kitty protocol support. ([#5](https://github.com/ratatui/bevy_ratatui/pull/5))
- add mouse event example
- Add more docs
- release ([#3](https://github.com/ratatui/bevy_ratatui/pull/3))
- Add docs and hello world example ([#2](https://github.com/ratatui/bevy_ratatui/pull/2))
- Add description to cargo.toml
- Prepare for initial crate release ([#1](https://github.com/ratatui/bevy_ratatui/pull/1))
- Add readme info
- add demo and tweak colors / timing
- Animate the background color when changing from positive to negative
- Add keys / instructions to readme
- Create LICENSE
- Disable bevy default features for speeding up compile times
- Add readme
- demonstrate how bevy makes changing state elsewhere in the app easy
- formatting
- add plugin per module
- rearrange to modules
- initial implementation

### Removed

- removed some cfg feature gates

## [0.14.0](https://github.com/ratatui/bevy_ratatui/compare/v0.13.0...v0.14.0) - 2026-12-08

Upgrading from 0.13? See the [0.13 → 0.14 migration guide](https://github.com/ratatui/bevy_ratatui/blob/v0.14.0/MIGRATION.md) (all snippets verified as doctests).

**Highlights:** `TerminalPlugins` / `WindowedPlugins` choose the backend by plugin group while `RatatuiContext` draws through either; Bevy keyboard input is forwarded by default (`TerminalMousePlugin` opts into mouse capture and `MouseCell`); terminal sessions persist in place with `suspend()` / `resume()`, bracketed paste, and unified `TerminalMode` handling; and the `windowed` backend now renders on the GPU via `bevy_terminal_ratatui` 0.12.2.

### Added

- [**breaking**] the terminal context persists; suspend and resume its session in place ([#160](https://github.com/ratatui/bevy_ratatui/pull/160))
- [**breaking**] Bevy input for both backends, with an opt-in TerminalMousePlugin ([#146](https://github.com/ratatui/bevy_ratatui/pull/146))
- enable bracketed paste for terminal sessions ([#144](https://github.com/ratatui/bevy_ratatui/pull/144))
- [**breaking**] choose the backend by plugin group, and draw through a backend-neutral RatatuiContext ([#143](https://github.com/ratatui/bevy_ratatui/pull/143))
- [**breaking**] require backend feature, clean up manifest features, and test combinations in CI ([#128](https://github.com/ratatui/bevy_ratatui/pull/128))
- create RatatuiContext in PreStartup and keep pre-existing context ([#126](https://github.com/ratatui/bevy_ratatui/pull/126))
- [**breaking**] unify keyboard forwarding with same-frame taps and focus loss ([#16](https://github.com/ratatui/bevy_ratatui/pull/16)) ([#123](https://github.com/ratatui/bevy_ratatui/pull/123))
- *(windowed)* add WindowedCursor, the terminal cell under the mouse ([#120](https://github.com/ratatui/bevy_ratatui/pull/120))
- [**breaking**] replace soft_ratatui with bevy_terminal_ratatui in the windowed backend ([#119](https://github.com/ratatui/bevy_ratatui/pull/119))

### Fixed

- *(windowed)* hide the view while the texture is unmeasured ([#165](https://github.com/ratatui/bevy_ratatui/pull/165))
- *(mouse)* show a press's cell in its update even under a flushed burst ([#158](https://github.com/ratatui/bevy_ratatui/pull/158))
- *(crossterm)* restore the Windows console input mode exactly after a session ([#155](https://github.com/ratatui/bevy_ratatui/pull/155))
- read at most 1024 terminal reports per update ([#154](https://github.com/ratatui/bevy_ratatui/pull/154))
- [**breaking**] one owner decides each key hold's lifetime at its birth ([#153](https://github.com/ratatui/bevy_ratatui/pull/153))
- *(windowed)* [**breaking**] follow camera changes, fit the camera viewport, never show the starting grid ([#152](https://github.com/ratatui/bevy_ratatui/pull/152))
- [**breaking**] refuse a terminal session when stdout is not a terminal or both backends are added ([#151](https://github.com/ratatui/bevy_ratatui/pull/151))
- [**breaking**] a stale terminal context cannot write a byte ([#148](https://github.com/ratatui/bevy_ratatui/pull/148))
- write no cursor show from a stale context, and require one show per session ([#140](https://github.com/ratatui/bevy_ratatui/pull/140))
- [**breaking**] make the terminal context the session ([#137](https://github.com/ratatui/bevy_ratatui/pull/137))
- [**breaking**] keep keyboard holds independent, and drop EmulationPolicy ([#135](https://github.com/ratatui/bevy_ratatui/pull/135))
- *(windowed)* map WindowedCursor from laid-out UI view and add WindowedSystems ([#127](https://github.com/ratatui/bevy_ratatui/pull/127))
- [**breaking**] restore the terminal exactly once, in order ([#104](https://github.com/ratatui/bevy_ratatui/pull/104)) ([#122](https://github.com/ratatui/bevy_ratatui/pull/122))

### Other

- *(deps)* update bevy_terminal_ratatui to 0.12.2 ([#171](https://github.com/ratatui/bevy_ratatui/pull/171))
- docs(readme), examples(bevy_keys): pre-0.14.0 polish ([#169](https://github.com/ratatui/bevy_ratatui/pull/169))
- *(deps)* update bevy_terminal_ratatui to 0.12.1 ([#168](https://github.com/ratatui/bevy_ratatui/pull/168))
- *(migration)* cover EventPlugin session requirement, 0.14 title, and recent windowed/input details ([#167](https://github.com/ratatui/bevy_ratatui/pull/167))
- context-owned fit latch, build-time view spawn, unified cursor guards and character lookup pipeline ([#166](https://github.com/ratatui/bevy_ratatui/pull/166))
- migration guide from 0.13, checked as doctests ([#157](https://github.com/ratatui/bevy_ratatui/pull/157))
- one camera pass, perp_dot cursor inversion, exit run condition, LIFO teardown and stricter library lints ([#164](https://github.com/ratatui/bevy_ratatui/pull/164))
- pure mouse transition, keys parsed once, session id as authority; fix mouse focus loss and fallback camera churn ([#163](https://github.com/ratatui/bevy_ratatui/pull/163))
- one source of truth for session modes, camera choice by data, collected teardown results ([#162](https://github.com/ratatui/bevy_ratatui/pull/162))
- plain mouse masks, one context-setup helper, one keyboard output path ([#161](https://github.com/ratatui/bevy_ratatui/pull/161))
- [**breaking**] one terminal-mode API: mode_enabled and enable_mode ([#156](https://github.com/ratatui/bevy_ratatui/pull/156))
- *(pty)* per-session retry checks, one termios verdict, no stale_leak ([#150](https://github.com/ratatui/bevy_ratatui/pull/150))
- gate MSRV and OS feature sets, the packaged examples, and library panics ([#149](https://github.com/ratatui/bevy_ratatui/pull/149))
- [**breaking**] one owner for terminal session modes, and a smaller input layer ([#147](https://github.com/ratatui/bevy_ratatui/pull/147))
- check restored termios from inside the PTY child, and run the PTY suite on macOS ([#138](https://github.com/ratatui/bevy_ratatui/pull/138))
- use run conditions, set_if_neq, and one session helper ([#134](https://github.com/ratatui/bevy_ratatui/pull/134))
- drop tests and examples that check upstream crates, and read input in Update ([#133](https://github.com/ratatui/bevy_ratatui/pull/133))
- trim and simplify doc comments, comments, and READMEs ([#132](https://github.com/ratatui/bevy_ratatui/pull/132))
- declare MSRV, test terminal-only builds, and run tests on macOS and Windows ([#131](https://github.com/ratatui/bevy_ratatui/pull/131))
- document single-draw rule and multi-system composition ([#129](https://github.com/ratatui/bevy_ratatui/pull/129))

## [0.13.0](https://github.com/ratatui/bevy_ratatui/compare/v0.12.0...v0.13.0) - 2026-10-12

### Other

- remove upcoming label from compatibility table ([#117](https://github.com/ratatui/bevy_ratatui/pull/117))
- update Bevy compatibility table ([#116](https://github.com/ratatui/bevy_ratatui/pull/116))
- upgraded to bevy 0.20.0 ([#115](https://github.com/ratatui/bevy_ratatui/pull/115))

## [0.12.0](https://github.com/ratatui/bevy_ratatui/compare/v0.11.1...v0.12.0) - 2026-09-11

### Fixed

- fix incorrect caching in workflows ([#96](https://github.com/ratatui/bevy_ratatui/pull/96))

### Other

- Update Bevy compatibility table ([#108](https://github.com/ratatui/bevy_ratatui/pull/108))
- Add a layout example and a layout stress test ([#112](https://github.com/ratatui/bevy_ratatui/pull/112))
- Fix the demo background color freezing on an early sign flip ([#111](https://github.com/ratatui/bevy_ratatui/pull/111))
- Narrow the windowed feature and drop patch-level version requirements ([#110](https://github.com/ratatui/bevy_ratatui/pull/110))
- Fix ErrorPlugin docs ([#109](https://github.com/ratatui/bevy_ratatui/pull/109))
- Don't restore the terminal in the eyre hook. ([#106](https://github.com/ratatui/bevy_ratatui/pull/106))
- Update bevy to `0.19` ([#98](https://github.com/ratatui/bevy_ratatui/pull/98))
- Add snake example
- Fix terminal input schedule ordering
- Small typo
- Delay modifier release by at least 1 tick
- Bump rand from 0.9.2 to 0.9.3 ([#94](https://github.com/ratatui/bevy_ratatui/pull/94))
- Bump bytes from 1.11.0 to 1.11.1 ([#84](https://github.com/ratatui/bevy_ratatui/pull/84))

## [0.11.1](https://github.com/ratatui/bevy_ratatui/compare/v0.11.0...v0.11.1) - 2026-02-18

### Other

- remove default crossterm dependency

## [0.11.0](https://github.com/ratatui/bevy_ratatui/compare/v0.10.0...v0.11.0) - 2025-11-12

### Other

- migration to bevy 0.18

## [0.10.0](https://github.com/ratatui/bevy_ratatui/compare/v0.9.3...v0.10.0) - 2025-11-12

### Other

- migration to bevy 0.17

## [0.9.3](https://github.com/ratatui/bevy_ratatui/compare/v0.9.2...v0.9.3) - 2025-10-06

### Other

- Bump tracing-subscriber from 0.3.19 to 0.3.20 ([#66](https://github.com/ratatui/bevy_ratatui/pull/66))
- bump soft_ratatui ([#68](https://github.com/ratatui/bevy_ratatui/pull/68))

## [0.9.2](https://github.com/ratatui/bevy_ratatui/compare/v0.9.1...v0.9.2) - 2025-05-27

### Other

- remove direct dependency on crossterm

## [0.9.1](https://github.com/ratatui/bevy_ratatui/compare/v0.9.0...v0.9.1) - 2025-05-26

### Other

- new feature for toggling crossterm context

## [0.9.0](https://github.com/ratatui/bevy_ratatui/compare/v0.8.3...v0.9.0) - 2025-05-13

### Fixed

- fixed workflows

### Other

- miscellaneous docs updates
- public facing module structure
- miscellaneous fixes for examples
- refactored for encapsulation of context type
- miscellaneous improvements and addressed comments
- rename window feature from 'soft' to 'windowed'
- integrate soft_ratatui for a windowed output mode

### Removed

- removed some cfg feature gates

## [0.8.3](https://github.com/ratatui/bevy_ratatui/compare/v0.8.2...v0.8.3) - 2025-04-27

### Other

- make control_c_interrupt public

## [0.8.2](https://github.com/ratatui/bevy_ratatui/compare/v0.8.1...v0.8.2) - 2025-04-27

### Other

- actually remove ctrl-c behavior from passthrough

## [0.8.1](https://github.com/ratatui/bevy_ratatui/compare/v0.8.0...v0.8.1) - 2025-04-27

### Fixed

- fixed issue when bevy/bevy_winit feature enabled

## [0.8.0](https://github.com/ratatui/bevy_ratatui/compare/v0.7.1...v0.8.0) - 2025-04-26

### Added

- Add passthrough `serde` feature

### Other

- make ctrl+c handling optional
- cargo fmt
- cargo fix --edition
- migration to bevy 0.16

## [0.7.1](https://github.com/ratatui/bevy_ratatui/compare/v0.7.0...v0.7.1) - 2025-03-21

### Other

- cleaned up README, examples
- transer ownership to cxreiff ([#39](https://github.com/ratatui/bevy_ratatui/pull/39))
- Bump the cargo-dependencies group across 1 directory with 4 updates ([#34](https://github.com/ratatui/bevy_ratatui/pull/34))

## [0.6.4](https://github.com/ratatui/bevy_ratatui/compare/v0.6.3...v0.6.4) - 2024-10-22

### Other

- Bump the cargo-dependencies group across 1 directory with 3 updates ([#24](https://github.com/ratatui/bevy_ratatui/pull/24))

## [0.6.3](https://github.com/ratatui/bevy_ratatui/compare/v0.6.2...v0.6.3) - 2024-08-27

### Other
- Bump ratatui from 0.28.0 to 0.28.1 in the cargo-dependencies group ([#21](https://github.com/ratatui/bevy_ratatui/pull/21))

## [0.6.2](https://github.com/ratatui/bevy_ratatui/compare/v0.6.1...v0.6.2) - 2024-08-13

### Other
- Bump ratatui from 0.27.0 to 0.28.0 in the cargo-dependencies group ([#20](https://github.com/ratatui/bevy_ratatui/pull/20))
- Bump the cargo-dependencies group with 2 updates ([#18](https://github.com/ratatui/bevy_ratatui/pull/18))

## [0.6.1](https://github.com/ratatui/bevy_ratatui/compare/v0.6.0...v0.6.1) - 2024-07-23

### Added
- Emit bevy_input keyboard events ([#13](https://github.com/ratatui/bevy_ratatui/pull/13))

### Other
- Removed dynamic_linking feature ([#17](https://github.com/ratatui/bevy_ratatui/pull/17))
- Pass crossterm key event to bevy key handling.

## [0.5.3](https://github.com/ratatui/bevy_ratatui/compare/v0.5.2...v0.5.3) - 2024-07-05

### Other
- Migrate to Bevy 0.14 ([#10](https://github.com/ratatui/bevy_ratatui/pull/10))

## [0.5.2](https://github.com/ratatui/bevy_ratatui/compare/v0.5.1...v0.5.2) - 2024-06-25

### Other
- Bump ratatui from 0.26.3 to 0.27.0 in the cargo-dependencies group ([#8](https://github.com/ratatui/bevy_ratatui/pull/8))

## [0.5.1](https://github.com/ratatui/bevy_ratatui/compare/v0.5.0...v0.5.1) - 2024-06-07

### Other
- Ensure kitty setup runs after terminal setup ([#6](https://github.com/ratatui/bevy_ratatui/pull/6))

## [0.5.0](https://github.com/ratatui/bevy_ratatui/compare/v0.4.0...v0.5.0) - 2024-06-05

### Added
- Add rest of crossterm events.

### Other
- Move mouse to separate plugin.
- Make kitty protocol configurable.
- Added kitty protocol support. ([#5](https://github.com/ratatui/bevy_ratatui/pull/5))
- Add mouse event example.
- Add more docs.

## [0.4.0](https://github.com/ratatui/bevy_ratatui/compare/v0.3.0...v0.4.0) - 2024-06-01

### Other
- Add docs and hello world example ([#2](https://github.com/ratatui/bevy_ratatui/pull/2))

- [3e7b6818](https://github.com/joshka/ratatui_bevy/commit/3e7b68186b896b8ddf5ab1a533e511ef8010a791): Initial implementation
- [f224c58a](https://github.com/joshka/ratatui_bevy/commit/f224c58a6d90807c51153a86ed03e60919d68f8f): Rearrange to modules
- [2e5a68fa](https://github.com/joshka/ratatui_bevy/commit/2e5a68fa45a09c46c1974f15d4c3ba0caaa7be2e): Add plugin per module
- [31bd387b](https://github.com/joshka/ratatui_bevy/commit/31bd387b75b224a0621a5d402acd5b5ff2fd5e29): Formatting
- [97004166](https://github.com/joshka/ratatui_bevy/commit/970041663ab9b09669fd57a3bc8c8276d1b48c04): Demonstrate how bevy makes changing state elsewhere in the app easy

  Some context: https://forum.ratatui.rs/t/how-do-i-represent-application-state-ergonomically/54/13
- [e35958a5](https://github.com/joshka/ratatui_bevy/commit/e35958a5ce47624b9e14255e62ba4c55ea2aaf44): Add readme
- [0c789e27](https://github.com/joshka/ratatui_bevy/commit/0c789e27084440329a23513bc3e778f8901faa94): Disable bevy default features for speeding up compile times
- [97bf55f6](https://github.com/joshka/ratatui_bevy/commit/97bf55f6000fa13efaea23da8826469ddca2a8c6): Create LICENSE
- [84d7155c](https://github.com/joshka/ratatui_bevy/commit/84d7155c7498fdd6ef785edc8487fc45b603ea8b): Add keys / instructions to readme
- [85d60840](https://github.com/joshka/ratatui_bevy/commit/85d608402ce58654e1f48fcbd8cb09def3358334): Animate the background color when changing from positive to negative
- [f3bc4c7c](https://github.com/joshka/ratatui_bevy/commit/f3bc4c7c4d9a21a83207b57545920ac3be78f24f): Add demo and tweak colors / timing
- [83603edf](https://github.com/joshka/ratatui_bevy/commit/83603edf13c5fe3e648835c9745d2bfd527b593f): Add readme info<!-- generated by git-cliff -->
