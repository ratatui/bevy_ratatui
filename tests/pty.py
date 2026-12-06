"""Drives tests/pty.rs under a real pseudo-terminal and checks raw escape bytes and termios.

Usage: python3 tests/pty.py <test binary>. Works for both unwind and `-C panic=abort` builds.
"""

import fcntl, os, re, select, signal, struct, subprocess, sys, tempfile, termios, time, tty

def attrs(fd):
    *flags_and_speeds, cc = termios.tcgetattr(fd)
    # PENDIN is kernel state (macOS sets it on a mode switch with pending input), not a setting.
    flags_and_speeds[3] &= ~getattr(termios, "PENDIN", 0)
    return b":".join(str(n).encode() for n in flags_and_speeds) + b":" + bytes(v if isinstance(v, int) else ord(v) for v in cc).hex().encode()


EXE = sys.argv[1]
if EXE in ("returned", "panicking", "unwound"):
    os.write(2, b"<" + EXE.encode() + b":" + attrs(0) + b">")
    sys.exit(0)
ENTER, LEAVE, SHOW = b"\x1b[?1049h", b"\x1b[?1049l", b"\x1b[?25h"
PUSH, POP = b"\x1b[>15u", b"\x1b[<1u"
MOUSE_ON = b"\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1015h\x1b[?1006h"
MOUSE_OFF = b"\x1b[?1006l\x1b[?1015l\x1b[?1003l\x1b[?1002l\x1b[?1000l"
FOCUS_ON, FOCUS_OFF = b"\x1b[?1004h", b"\x1b[?1004l"
PASTE_ON, PASTE_OFF = b"\x1b[?2004h", b"\x1b[?2004l"
QUERY, PANIC = b"\x1b[?u\x1b[c", b"panicked at"
ABORTED = -signal.SIGABRT
failures = []


def run(scenario, kitty=False, stdout=None, env=None, pipe=None, silent=False):
    """A `silent` terminal answers no queries.

    `pipe` is the master and slave of a non-blocking second terminal for stdout (`stdout_pty`), so
    stdout stays a terminal: read into the output and the returned wire (stdout alone), filled on
    `<FILL>` (or, after `<FILL-AT-QUERY>`, as the next Kitty query arrives) so writes fail, and
    drained of the filler on `<DRAIN>`."""
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
    # Mutate VEOF to a non-default value so exact termios restoration is distinguished from reset.
    before = termios.tcgetattr(slave)
    before[6][termios.VEOF] = b"\x05"
    termios.tcsetattr(slave, termios.TCSANOW, before)
    before = attrs(slave)

    if pipe:
        os.set_blocking(pipe[1], False)
        stdout = pipe[1]
    child = subprocess.Popen(
        [EXE],
        env={**(os.environ if env is None else env), "PTY_SCENARIO": scenario, "PTY_PYTHON": sys.executable},
        stdin=slave,
        stdout=slave if stdout is None else stdout,
        stderr=slave,
        start_new_session=True,
        # Adopt the PTY slave as controlling terminal so `/dev/tty` sizes it even when
        # stdout is another PTY or a file and `$TERM`/`tput` are unavailable.
        preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0),
    )
    out, wire, snaps, queries, deadline = b"", b"", [], 0, time.monotonic() + 45
    sent_keys = sent_key = sent_paste = sent_cursor = False
    pending = sentinels = filled = fills = query_fills = drains = rollbacks = 0

    def slurp():
        nonlocal out, wire
        while pipe and not filled and select.select([pipe[0]], [], [], 0)[0]:
            data = os.read(pipe[0], 1 << 16)
            out, wire = out + data, wire + data

    def barrier():  # Bytes reach a PTY master late: queue a NUL behind them and read up to it.
        nonlocal out, wire
        select.select([], [pipe[1]], [], 5)  # Never full here: drained, or not yet filled.
        os.write(pipe[1], b"\0")
        data = b""
        while not data.endswith(b"\0"):
            data += os.read(pipe[0], 1 << 16)
        out, wire = out + data[:-1], wire + data[:-1]

    def fill():
        nonlocal filled
        barrier()
        while True:  # A terminal frees room as its buffers settle: refill until a pause frees none.
            added = 0
            for chunk in (4096, 1):
                try:
                    while True:
                        added += os.write(pipe[1], b"\0" * chunk)
                except BlockingIOError:
                    pass
            filled += added
            if not added:
                break
            time.sleep(0.05)

    while time.monotonic() < deadline:
        slurp()
        if select.select([master], [], [], 0.05)[0]:
            try:
                chunk = os.read(master, 1 << 16)
            except OSError:
                break
            if not chunk:
                break
            out += chunk
        elif child.poll() is not None:
            while select.select([master], [], [], 0)[0]:
                try:
                    chunk = os.read(master, 1 << 16)
                except OSError:
                    break
                if not chunk:
                    break
                out += chunk
            break
        if not sent_keys and b"<SEND-KEYS>" in out:
            os.write(master, b"a\x1b[Ob\x1b[Ic")
            sent_keys = True
        if not sent_paste and b"<SEND-PASTE>" in out:
            payload = "héllo\nworld".encode()
            # Model what a terminal sends with bracketed paste on or off in the current session.
            on = PASTE_ON in out.rsplit(ENTER, 1)[-1]
            os.write(master, b"\x1b[200~" + payload + b"\x1b[201~" if on else payload)
            sent_paste = True
        if pipe and out.count(b"<FILL>") > fills:
            fills += 1
            fill()
            os.write(master, b"\n")
        if pipe and out.count(b"<DRAIN>") > drains:
            drains += 1
            while filled:
                filled -= len(os.read(pipe[0], filled))
            os.write(master, b"\n")
        if pipe and out.count(b"<ROLLED-BACK>") > rollbacks:
            rollbacks += 1
            barrier()
            focus = re.findall(re.escape(FOCUS_ON) + b"|" + re.escape(FOCUS_OFF), wire.rsplit(ENTER, 1)[-1])
            check(scenario, focus == [FOCUS_ON, FOCUS_OFF], f"focus not rolled back before its retry: {focus!r}")
            os.write(master, b"\n")
        if scenario == "dispatch_panic" and not sent_cursor and QUERY in out:  # Row 0: underflows.
            sent_cursor = os.write(master, b"\x1b[0;1R")
        if not sent_key and b"<SEND-KEY>" in out:
            os.write(master, b"y")
            sent_key = True
        for _ in range(out.count(b"<PENDING>") - pending):
            os.write(master, b"!x\n")
            pending += 1
        for _ in range(out.count(b"<SENTINEL>") - sentinels):
            os.write(master, b"!\n")
            sentinels += 1
        for _ in range(0 if silent else out.count(QUERY) - queries):
            if pipe and out.count(b"<FILL-AT-QUERY>") > query_fills:
                query_fills += 1
                fill()
            os.write(master, (b"\x1b[?0u" if kitty else b"") + b"\x1b[?62c")
            queries += 1
        for _ in range(out.count(b"<SNAP>") - len(snaps)):
            snaps.append(attrs(slave))
            os.write(master, b"\n")
    else:
        child.kill()
        failures.append(f"{scenario}: timed out")
    slurp()
    os.close(master)
    os.close(slave)
    rc = child.wait()
    if pipe:  # Discard exactly the filler left in stdout, then keep what the child wrote after it.
        while filled:
            filled -= len(os.read(pipe[0], filled))
        barrier()
    reports = re.findall(rb"<(returned|panicking|unwound):([^>]*)>", out)
    expected = {0: b"returned", 101: b"unwound", ABORTED: b"panicking"}.get(rc)
    if rc == 101:
        check(scenario, any(tag == b"panicking" for tag, _ in reports), "missing panic hook report")
    check(scenario, reports and reports[-1][0] == expected, "missing final termios report")
    bad = [value for _, value in reports if value != before]
    check(scenario, not bad, f"termios differs from {before!r}: {bad[:2]!r}")
    return out, rc, before, snaps, wire


def stdout_pty():
    """A second terminal for stdout, raw so bytes pass unchanged: its master, read only by the
    driver, and its slave, the child's stdout."""
    master, slave = os.openpty()
    tty.setraw(slave)
    return master, slave


def check(scenario, condition, what):
    if not condition:
        failures.append(f"{scenario}: {what}")


def ordered(scenario, out, sessions, unwritable=0):
    """Sessions never overlap: each enters, then leaves and shows the cursor, once, in that order.
    The last `unwritable` sessions, torn down into a full pipe on purpose, may lack those bytes."""
    head, *chunks = out.split(ENTER)
    ends = [chunk.count(LEAVE + SHOW) if chunk.count(LEAVE) == chunk.count(SHOW) == chunk.count(LEAVE + SHOW)
            else -1 for chunk in chunks]
    complete = sessions - unwritable
    check(scenario, len(chunks) == sessions and LEAVE not in head and SHOW not in head
          and ends[:complete] == [1] * complete and all(end in (0, 1) for end in ends[complete:]),
          f"not one enter, leave then show in each of {sessions} sessions: {ends}")
    return chunks


def session(scenario, out, kitty, mouse, sessions):
    # `TerminalPlugins` forwards keys by default, which turns focus reporting on for each session
    # that reaches an update: none of the hand-made sessions here, nor `suspend`'s first one.
    focus = {"suspend": sessions - 1, "stale": 0, "stale_write": 0, "lock_order": 0, "dispatch_panic": 0, "race": 0}.get(scenario, sessions)
    # `TerminalContextPlugin` enables paste on every session that reaches an update, including those
    # the app inserts; these scenarios make theirs by hand without it (`stale` opts in by hand).
    paste = {"suspend": sessions - 1, "stale_write": sessions - 1, "lock_order": 0, "dispatch_panic": 0, "race": 0}.get(scenario, sessions)
    modes = {PUSH: (POP, sessions if kitty else 0), MOUSE_ON: (MOUSE_OFF, sessions if mouse else 0),
             FOCUS_ON: (FOCUS_OFF, focus), PASTE_ON: (PASTE_OFF, paste)}
    chunks = ordered(scenario, out, sessions)
    # A session with a mode turns it on once after its own enter, and off once before its leave.
    setups = [chunk.split(LEAVE, 1)[0] for chunk in chunks]
    for on, (off, count) in modes.items():
        check(scenario, out.count(on) == out.count(off) == count, f"{on!r} not in {count} sessions")
        with_mode = [setup for setup in setups if on in setup]
        check(scenario, len(with_mode) == count and all(
            setup.count(on) == setup.count(off) == 1 and setup.find(on) < setup.find(off) for setup in with_mode
        ), f"{on!r} not on then off once in each of {count} sessions")
    # Its modes stay on until teardown: from its first mode off to its leave, only its offs, in
    # reverse enable order (last on, first off).
    for setup in setups:
        on_order = sorted((setup.find(on), off) for on, (off, _) in modes.items() if on in setup)
        offs = [off for _, off in reversed(on_order)]
        first = min((setup.find(off) for off in offs if off in setup), default=len(setup))
        check(scenario, setup[first:] == b"".join(offs),
              f"not LIFO mode offs before the leave: {setup[first:]!r} != {b''.join(offs)!r}")
    if sessions == 1 and PANIC in out:
        panic = out.index(PANIC)
        check(scenario, b"\x1b" not in out[panic:], f"escapes after panic: {out[panic:]!r}")


def scenario(name, kitty=False, mouse=False, sessions=1, **run_args):
    out, rc, before, snaps, _ = run(name, kitty, **run_args)
    if os.environ.get("PTY_VERBOSE"):
        print(f"--- {name} (exit {rc})\n{out!r}")
    session(name, out, kitty, mouse, 1 if rc == ABORTED else sessions)
    return out, rc, before, snaps


out, rc, *_ = scenario("exit", kitty=True, mouse=True)
check("exit", b"hello" in out, "neutral draw did not reach the terminal")
ran = out.find(b"<RUN-RETURNED>")
check("exit", rc in (101, ABORTED) and -1 < ran < out.find(PANIC), "no post-exit panic")
check("exit", b"\x1b" not in out[ran:], "escapes after app exit")

out, rc, before, snaps = scenario("retained_exit", kitty=True, mouse=True)
alive = out.find(b"<APP-ALIVE>")
check("retained_exit", rc == 0 and snaps == [before], "termios not restored while App alive")
check("retained_exit", alive > out.rfind(LEAVE) and b"\x1b" not in out[alive:], "escapes after AppExit")

out, rc, *_ = scenario("panic", kitty=True, mouse=True)
check("panic", rc in (101, ABORTED), f"unexpected exit {rc}")

out, rc, *_ = scenario("worker_panic", mouse=True)
check("worker_panic", QUERY in out and b"worker thread panic" in out, "missing query or panic")

out, rc, *_ = scenario("abort", kitty=True, mouse=True)
check("abort", rc == ABORTED and out.find(LEAVE) < out.find(b"<USER-HOOK>"), "hook order")

out, rc, *_ = scenario("hook_after")
check("hook_after", b"<LATE-HOOK>" in out and PANIC in out, "late hook not preserved")

out, rc, *_ = scenario("paste", mouse=True, sessions=2)
check("paste", rc == 0, f"paste did not arrive as one message without keys: {out!r}")

out, rc, *_ = scenario("forwarding", kitty=True)
check("forwarding", rc == 0, f"unexpected exit {rc}: {out!r}")
out, rc, *_ = scenario("forwarding_panic", kitty=True)
check("forwarding_panic", rc in (101, ABORTED) and b"panic with focus reporting enabled" in out, "panic path")

# Under `-C panic=abort` the scenario skips the caught panic that ends its last session.
out, rc, *_ = scenario("mouse_sessions", mouse=True, sessions=3)
unwind = b"<UNWIND:true>" in out
check("mouse_sessions", unwind or b"<UNWIND:false>" in out, "the last step did not run")
check("mouse_sessions", rc == 0 and out.count(PANIC) == unwind and (b"end the session" in out) == unwind,
      f"unexpected exit {rc}: {out!r}")

out, rc, *_ = scenario("key_sessions", kitty=True, sessions=3)
unwind = b"<UNWIND:true>" in out
check("key_sessions", unwind or b"<UNWIND:false>" in out, "the last step did not run")
check("key_sessions", rc == 0 and out.count(PANIC) == unwind and (b"end the session" in out) == unwind,
      f"unexpected exit {rc}: {out!r}")

# A context that exists before `ContextSystems` is kept, and still gets every session mode.
for name in ("preexisting_insert", "preexisting_pre_startup"):
    out, rc, *_ = scenario(name, kitty=True, mouse=True)
    check(name, rc == 0, f"unexpected exit {rc}: {out!r}")


def retry(name, kitty, sessions, unwritable=0):
    """Enabling modes into a full stdout fails without a panic, each failed enable rolled back once
    (no more queue behind stuck bytes), and they are retried once stdout drains. `sessions` maps,
    per session, each mode to its enables, each disabled before the next and the last before its own
    leave, and `QUERY` to its probes. Judged on stdout alone, so markers on the PTY cannot split its
    bytes; an unwritable session's teardown may be missing whole."""
    pipe = stdout_pty()
    out, rc, _, _, wire = run(name, kitty, pipe=pipe)
    for fd in pipe:
        os.close(fd)
    if os.environ.get("PTY_VERBOSE"):
        print(f"--- {name} (exit {rc})\n{out!r}")
    check(name, rc == 0, f"unexpected exit {rc}: {out!r}")
    offs = {PUSH: POP, MOUSE_ON: MOUSE_OFF, FOCUS_ON: FOCUS_OFF, PASTE_ON: PASTE_OFF}
    for i, (chunk, counts) in enumerate(zip(ordered(name, wire, len(sessions), unwritable), sessions)):
        setup, torn = chunk.split(LEAVE, 1)[0], LEAVE in chunk
        check(name, chunk in (setup, setup + LEAVE + SHOW), f"session {i + 1}: bytes after its leave")
        for on, count in counts.items():
            if on in offs:  # A missing teardown lacks the last disable.
                tokens = re.findall(re.escape(on) + b"|" + re.escape(offs[on]), setup)
                expected = ([on, offs[on]] * count)[:2 * count - (not torn)]
                check(name, tokens == expected, f"session {i + 1}: {tokens!r} not {expected!r}")
            else:
                check(name, setup.count(on) == count, f"session {i + 1}: not {count} {on!r}")


# Capture rolled back twice, then on; focus on. Then capture on by hand, focus rolled back and
# retried, and that session torn down into a full pipe on purpose.
retry("capture_retry", False, [{MOUSE_ON: 3, FOCUS_ON: 1}, {MOUSE_ON: 1, FOCUS_ON: 2}], unwritable=1)
# The plugin's session, its first update into a full stdout: paste rolled back and reported, then on.
retry("startup_paste", False, [{PASTE_ON: 2}])
# Three sessions: the plugin's, paste on with Kitty rolled back, then Kitty on; paste rolled back
# with Kitty refused behind it, then both on; with paste on, a probe that would block, then Kitty
# on. A completed probe is not repeated in its session.
retry("modes_retry", True, [{PASTE_ON: 1, PUSH: 2, QUERY: 1}, {PASTE_ON: 2, PUSH: 1, QUERY: 1},
                            {PASTE_ON: 1, PUSH: 1, QUERY: 2}])

out, rc, *_ = scenario("silent", silent=True)
check("silent", rc == 0 and out.count(QUERY) == 1, f"unexpected exit {rc}, or probed again: {out!r}")

out, rc, *_ = scenario("startup_context", kitty=True, mouse=True)
check("startup_context", rc == 0, f"unexpected exit {rc}: {out!r}")

out, rc, *_ = scenario("startup_kitty", kitty=True)
check("startup_kitty", rc == 0, f"unexpected exit {rc}: {out!r}")

# Under `-C panic=abort` the scenario skips the caught panic and the session after it.
out, rc, before, snaps, _ = run("suspend")
unwind = b"<UNWIND:true>" in out
session("suspend", out, False, False, 3 if unwind else 2)
check("suspend", rc == 0 and snaps == [before], f"terminal not released, or failed: {out!r}")
check("suspend", all(b"same" in chunk.split(LEAVE)[0] for chunk in out.split(ENTER)[1:]),
      "a session did not draw its whole first frame")
# Resuming replaces the revoked terminal, which hid its cursor: it relinquished its session as it
# ended, so Ratatui's drop writes nothing and has nothing to fail.
check("suspend", b"Failed to show the cursor:" not in out, f"a revoked terminal's drop wrote: {out!r}")

out, rc, *_ = scenario("stale", kitty=True, mouse=True, sessions=2)
second = out.rfind(ENTER)
stale = out.find(b"<STALE-DROPPED>")
check("stale", out.find(ENTER) < out.find(b"<REFUSED>") < out.find(LEAVE), "second init not refused")
check("stale", b"caught panic" in out, "the intended panic did not happen")
check("stale", rc == ABORTED or (rc == 0 and second < stale), f"stale marker missing: {out!r}")
stale_paste = out.find(b"<STALE-PASTE>")
check("stale", rc == ABORTED or (second < stale_paste and PASTE_ON not in out[second:stale_paste]),
      "a stale context enabled paste on the new session")
check(
    "stale",
    rc == ABORTED or not any(off in out[second:stale] for off in (LEAVE, POP, MOUSE_OFF, PASTE_OFF, SHOW)),
    "stale drop wrote to the new session",
)

# Not a byte from a context whose session ended mid-render, with no session or a replacement live.
out, rc, *_ = scenario("stale_write", sessions=2)
check("stale_write", rc == ABORTED or out.rfind(ENTER) < out.find(b"<NEW-BEGIN>") < out.rfind(LEAVE),
      "no replacement session around the stale writes")
for first, last in ((b"<STALE-BEGIN>", b"<STALE-END>"), (b"<NEW-BEGIN>", b"<NEW-END>")):
    begin, end = out.find(first), out.find(last)
    check("stale_write", rc == ABORTED or (rc == 0 and -1 < begin < end), f"a stale write succeeded: {out!r}")
    check("stale_write", rc == ABORTED or out[begin + len(first):end] == b"",
          f"stale context wrote: {out[begin:end + len(last)]!r}")
if sys.platform.startswith("linux"):  # The exact rendezvous reads the drawer's `/proc` stat.
    out, rc, *_ = scenario("lock_order")
    check("lock_order", rc in (0, ABORTED) and b"panic holding stdout" in out, f"unexpected exit {rc}: {out!r}")
out, rc, *_ = scenario("dispatch_panic", silent=True)
# The overflow message is crossterm 0.29's cursor-reply parser; an upgrade that fixes it fails here.
check("dispatch_panic", b"subtract with overflow" in out and rc in (101, ABORTED), f"exit {rc}, no panic in dispatch: {out!r}")

# Stdout is a terminal, filled: `EnterAlternateScreen` fails after raw mode is enabled.
# Strip `$TERM` and `PATH` so `tput` cannot hide a broken controlling-terminal size lookup.
no_tput = {k: v for k, v in os.environ.items() if k != "TERM"} | {"PATH": "/"}
pipe = stdout_pty()
out, rc, before, snaps, wire = run("rollback", env=no_tput, pipe=pipe)
for fd in pipe:
    os.close(fd)
if os.environ.get("PTY_VERBOSE"):
    print(f"--- rollback (exit {rc})\n{out!r}")
check("rollback", rc == 0 and snaps == [before, before], "raw mode not rolled back")
check("rollback", b"\x1b" not in out, f"wrote escapes to a terminal: {wire!r}")

# Stdout is a file, the controlling terminal still the PTY: refused, nothing written or changed.
with tempfile.TemporaryFile() as file:
    out, rc, before, snaps, _ = run("redirected", stdout=file.fileno())
    file.seek(0)
    written = file.read()
check("redirected", rc == 0 and snaps == [before], f"exit {rc}, or termios changed: {out!r}")
check("redirected", b"\x1b" not in out and written == b"", f"bytes written: {written!r}")

out, rc, before, snaps, _ = run("both_backends")
check("both_backends", rc == 0 and snaps[:1] in ([], [before]) and b"\x1b" not in out.split(b"<SNAP>")[0], f"{out!r}")

out, rc, *_ = scenario("race", sessions=20)
tokens = {ENTER: "h", LEAVE: "l", PANIC: "P"}
found = sorted((m.start(), c) for t, c in tokens.items() for m in re.finditer(re.escape(t), out))
events = "".join(c for _, c in found)
check("race", re.fullmatch("(hlP)+", events) and (len(events) == 60 or rc == ABORTED), events)

out, rc, *_ = run("invalid_frame_cursor")
head, *chunks = out.split(ENTER)
check("invalid_frame_cursor", rc == 0 and PANIC not in out and len(chunks) == 1 and LEAVE not in head
      and chunks[0].count(LEAVE) == 1 and b"valid" in chunks[0].split(LEAVE)[0]
      and chunks[0].split(LEAVE)[1].startswith(SHOW), f"invalid cursor failed: {out!r}")

out, rc, before, snaps, _ = run("borrow_raw_mode")
chunks = ordered("borrow_raw_mode", out, 2)
check("borrow_raw_mode", rc == 0 and len(snaps) == 4 and snaps[0] != before and snaps[:3] == [snaps[0]] * 3 and snaps[3] == before,
      f"caller-owned raw mode changed: {snaps!r}")
if len(chunks) == 2:
    check("borrow_raw_mode", (PASTE_ON + PASTE_OFF + LEAVE + SHOW) in chunks[0]
          and not any(t in chunks[1] for t in (PASTE_ON, PASTE_OFF)), f"paste leaked: {out!r}")

for failure in failures:
    print(f"FAIL {failure}")
print(f"pty: {'FAILED' if failures else 'ok'}")
sys.exit(1 if failures else 0)
