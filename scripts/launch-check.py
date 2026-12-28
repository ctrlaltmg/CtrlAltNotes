#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
"""Start a built desktop app and make sure it is still running a few seconds later.

    scripts/launch-check.py target/debug/ctrlaltnotes-desktop

The other tests use the test host, so an app that stops while starting (a plugin that refuses its
configuration, for example) would pass them all. On macOS and Linux the app gets an empty home
folder, so a vault on this computer is never touched; on Windows it opens at the lock screen of
whatever is there. Linux without a screen uses xvfb-run."""
import os, pathlib, shutil, subprocess, sys, tempfile, time

SECONDS = 8 * int(os.environ.get("CAN_SLOW_FACTOR", "1"))


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    app = pathlib.Path(sys.argv[1])
    if not app.is_file() and app.with_suffix(".exe").is_file():
        app = app.with_suffix(".exe")
    if not app.is_file():
        sys.exit(f"no app at {app}")
    cmd = [str(app.resolve())]
    if sys.platform.startswith("linux") and not (os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY")):
        xvfb = shutil.which("xvfb-run") or sys.exit("needs a screen or xvfb-run")
        cmd = [xvfb, "-a", *cmd]
    home = tempfile.mkdtemp()
    try:
        run(cmd, home)
    finally:
        shutil.rmtree(home, ignore_errors=True)   # a web view helper may still be closing a file


def run(cmd, home):
    with tempfile.TemporaryFile() as log:
        env = {k: v for k, v in os.environ.items() if not k.startswith("XDG_") or k == "XDG_RUNTIME_DIR"}
        if os.name != "nt":
            env["HOME"] = home
        # its own process group, so that xvfb-run and the web view's helpers stop with it
        p = subprocess.Popen(cmd, env=env, stdout=log, stderr=log, start_new_session=os.name != "nt")
        end = time.monotonic() + SECONDS
        while time.monotonic() < end and p.poll() is None:
            time.sleep(0.2)
        code = p.poll()
        if code is None:
            if os.name == "nt":
                p.kill()
            else:
                os.killpg(p.pid, 15)
            p.wait(timeout=30)
            print(f"the app started and stayed open for {SECONDS} s")
            return
        log.seek(0)
        sys.exit(f"the app stopped while starting (exit code {code}):\n{log.read().decode(errors='replace')[-3000:]}")


if __name__ == "__main__":
    main()
