"""Drives tests/pty.rs under a real pseudo-terminal and checks raw escape bytes and termios.

Usage: python3 tests/pty.py <test binary>. Works for both unwind and `-C panic=abort` builds.
"""

import fcntl, os, re, select, signal, struct, subprocess, sys, termios, time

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


def run(scenario, kitty=False, stdout=None, env=None):
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
    # Mutate VEOF to a non-default value so exact termios restoration is distinguished from reset.
    before = termios.tcgetattr(slave)
    before[6][termios.VEOF] = b"\x05"
    termios.tcsetattr(slave, termios.TCSANOW, before)
    before = attrs(slave)

    child = subprocess.Popen(
        [EXE],
        env={**(os.environ if env is None else env), "PTY_SCENARIO": scenario, "PTY_PYTHON": sys.executable},
        stdin=slave,
        stdout=slave if stdout is None else stdout,
        stderr=slave,
        start_new_session=True,
        # Adopt the PTY slave as controlling terminal so `/dev/tty` sizes it even when
        # stdout is a pipe and `$TERM`/`tput` are unavailable.
        preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0),
    )
    out, snaps, queries, deadline = b"", [], 0, time.monotonic() + 45
    sent_keys = sent_paste = False
    pending = 0
    while time.monotonic() < deadline:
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
            # Model what a terminal sends with bracketed paste on or off.
            os.write(master, b"\x1b[200~" + payload + b"\x1b[201~" if PASTE_ON in out else payload)
            sent_paste = True
        for _ in range(out.count(b"<PENDING>") - pending):
            os.write(master, b"!x\n")
            pending += 1
        for _ in range(out.count(QUERY) - queries):
            os.write(master, (b"\x1b[?0u" if kitty else b"") + b"\x1b[?62c")
            queries += 1
        for _ in range(out.count(b"<SNAP>") - len(snaps)):
            snaps.append(attrs(slave))
            os.write(master, b"\n")
    else:
        child.kill()
        failures.append(f"{scenario}: timed out")
    os.close(master)
    os.close(slave)
    rc = child.wait()
    reports = re.findall(rb"<(returned|panicking|unwound):([^>]*)>", out)
    expected = {0: b"returned", 101: b"unwound", ABORTED: b"panicking"}.get(rc)
    if rc == 101:
        check(scenario, any(tag == b"panicking" for tag, _ in reports), "missing panic hook report")
    check(scenario, reports and reports[-1][0] == expected, "missing final termios report")
    bad = [value for _, value in reports if value != before]
    check(scenario, not bad, f"termios differs from {before!r}: {bad[:2]!r}")
    return out, rc, before, snaps, all(value == before for _, value in reports)


def check(scenario, condition, what):
    if not condition:
        failures.append(f"{scenario}: {what}")


def session(scenario, out, before, after, kitty, mouse, sessions):
    # `TerminalPlugins` forwards keys by default, which turns focus reporting on for each session
    # that reaches an update: none of the hand-made sessions here, nor `suspend`'s first one.
    focus_sessions = {"suspend": 1, "stale": 0, "stale_leak": 0, "race": 0}.get(scenario, sessions)
    focus = focus_sessions == sessions
    check(scenario, out.count(FOCUS_ON) == out.count(FOCUS_OFF) == focus_sessions, "focus mismatch")
    # Only `TerminalContextPlugin` enables paste automatically: these scenarios create their contexts
    # by hand and never opt in (`stale` opts in by hand, so it keeps the session count).
    paste_sessions = {"suspend": 1, "stale_leak": 0, "race": 0, "mouse_sessions": 1, "key_sessions": 1,
                      "preexisting_insert": 0, "preexisting_pre_startup": 0}.get(scenario, sessions)
    check(scenario, out.count(PASTE_ON) == paste_sessions, "not one paste enable per configured session")
    check(scenario, out.count(PASTE_OFF) == paste_sessions, "not one paste disable per configured session")
    bare = (POP if kitty else b"") + (MOUSE_OFF if mouse else b"") + LEAVE + SHOW
    teardown = (FOCUS_OFF if focus else b"") + bare
    check(scenario, after, "termios not restored to exact baseline")
    check(scenario, out.count(ENTER) == out.count(LEAVE) == sessions, "not one leave per enter")
    check(scenario, out.count(teardown) == sessions, f"teardown not {teardown!r} x{sessions}")
    check(scenario, out.count(FOCUS_OFF + bare) == focus_sessions, "focus not disabled at teardown")
    check(scenario, out.count(SHOW) == sessions, f"{out.count(SHOW)} cursor shows for {sessions} sessions")
    check(scenario, out.count(PUSH) == out.count(POP) == (sessions if kitty else 0), "kitty mismatch")
    check(scenario, out.count(MOUSE_ON) == out.count(MOUSE_OFF) == (sessions if mouse else 0), "mouse mismatch")
    # Sessions never overlap: each capturing one turns capture on once, after its own enter.
    for setup in out.split(ENTER)[1:] if mouse else []:
        check(scenario, setup[:setup.find(LEAVE)].count(MOUSE_ON) == 1, "not one capture per session")
    if paste_sessions:
        check(scenario, out.count(PASTE_OFF + teardown) == paste_sessions, "paste not disabled at teardown")
    if sessions == 1:
        for setup in [PUSH] * kitty + [MOUSE_ON] * mouse + [FOCUS_ON] * focus + [PASTE_ON] * bool(paste_sessions):
            check(scenario, out.find(ENTER) < out.find(setup), f"{setup!r} before enter")
        if PANIC in out:
            panic = out.index(PANIC)
            check(scenario, out.rfind(teardown) + len(teardown) <= panic, "teardown after panic")
            check(scenario, b"\x1b" not in out[panic:], f"escapes after panic: {out[panic:]!r}")


def scenario(name, kitty=False, mouse=False, sessions=1, **run_args):
    out, rc, before, snaps, after = run(name, kitty, **run_args)
    if os.environ.get("PTY_VERBOSE"):
        print(f"--- {name} (exit {rc})\n{out!r}")
    sessions = 1 if rc == ABORTED else sessions
    session(name, out, before, after, kitty, mouse, sessions)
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

out, rc, *_ = scenario("paste")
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

out, rc, *_ = scenario("key_sessions", sessions=3)
check("key_sessions", rc == 0, f"unexpected exit {rc}: {out!r}")

# A context that exists before `ContextSystems` is kept, so no Kitty mode, but `TerminalMousePlugin`
# still captures the mouse for it.
for name in ("preexisting_insert", "preexisting_pre_startup"):
    out, rc, *_ = scenario(name, kitty=False, mouse=True)
    check(name, rc == 0 and QUERY not in out, f"unexpected exit {rc} or Kitty query: {out!r}")

out, rc, *_ = scenario("startup_context", kitty=True, mouse=True)
check("startup_context", rc == 0, f"unexpected exit {rc}: {out!r}")

out, rc, *_ = scenario("startup_kitty", kitty=True)
check("startup_kitty", rc == 0, f"unexpected exit {rc}: {out!r}")

out, rc, before, snaps = scenario("suspend", sessions=2)
check("suspend", rc == 0 and snaps == [before], f"terminal not released, or failed: {out!r}")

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

out, rc, *_ = scenario("stale_leak", sessions=8)
check("stale_leak", rc in (0, ABORTED), f"stale drops leaked their buffers: {out!r}")

read_fd, write_fd = os.pipe()
os.close(read_fd)  # `EnterAlternateScreen` fails with EPIPE after raw mode is enabled
# Strip `$TERM` and `PATH` so `tput` cannot hide a broken controlling-terminal size lookup.
no_tput = {k: v for k, v in os.environ.items() if k != "TERM"} | {"PATH": "/"}
out, rc, before, snaps, after = run("rollback", stdout=write_fd, env=no_tput)
os.close(write_fd)
if os.environ.get("PTY_VERBOSE"):
    print(f"--- rollback (exit {rc})\n{out!r}")
check("rollback", rc == 0 and snaps == [before, before], "raw mode not rolled back")
check("rollback", after, "termios not restored")
check("rollback", b"\x1b" not in out, "wrote escapes to terminal")

out, rc, *_ = scenario("race", sessions=20)
tokens = {ENTER: "h", LEAVE: "l", PANIC: "P"}
found = sorted((m.start(), c) for t, c in tokens.items() for m in re.finditer(re.escape(t), out))
events = "".join(c for _, c in found)
check("race", re.fullmatch("(hlP)+", events) and (len(events) == 60 or rc == ABORTED), events)

for failure in failures:
    print(f"FAIL {failure}")
print(f"pty: {'FAILED' if failures else 'ok'}")
sys.exit(1 if failures else 0)
