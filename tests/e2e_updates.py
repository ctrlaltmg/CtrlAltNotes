# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
"""Browser end-to-end test of the update screens (docs/technical/25-updates.md): the one-time
question after unlocking, the Settings section, the offer and "Update now"; and of links in a note,
which the app shell opens. The app shell's update commands (check, install) are mocked in the page;
everything else goes to the real test host. Where the app cannot update itself (iPhone, iPad) nothing is shown or asked.

Run:  cargo build -p ctrlaltnotes-test-host && python3 tests/e2e_updates.py target/debug/ctrlaltnotes-test-host
"""
import base64, json, os, pathlib, re, subprocess, sys, tempfile
from playwright.sync_api import sync_playwright, expect
expect.set_options(timeout=5000 * int(os.environ.get("CAN_SLOW_FACTOR", "1")))   # more only on an emulated processor

BIN = sys.argv[1]
PW = "Tangerine Lantern Walrus Quartz 92"
tmp = tempfile.mkdtemp()
proc = subprocess.Popen([BIN, "--vault", tmp + "/vault"], stdout=subprocess.PIPE, text=True,
                        env={**os.environ, "CTRLALTNOTES_TEST_HOST": "1"})
url = None
for line in proc.stdout:
    m = re.search(r"(http://localhost:\d+/#[0-9a-f]{64})", line)
    if m:
        url = m.group(1); break
assert url, "server did not print its URL"
ok = []
def check(name, cond=True):
    assert cond, name
    ok.append(name); print("ok -", name)

# The app shell, as on a computer (or Android): `mode` is what status.updates says, and the
# update commands answer from window.__upd. Calls are recorded in window.__calls.
SHELL = """
  ((mode) => { const tok = location.hash.slice(1); window.__calls = [];
    window.__upd = { check: null, offer: { available: true, version: '0.1.0-alpha.99', notes: 'Get it at example.com' }, install: { status: 'started' } };
    class Channel { constructor() { this.onmessage = null; } }
    window.__TAURI__ = { core: { Channel, invoke: async (c, a) => {
      if (c === 'events') return null;
      const cmd = a.cmd, args = a.args;
      window.__calls.push([cmd, args]);
      if (cmd === 'set_update_check') { window.__upd.check = args.on; return { ok: true }; }
      if (cmd === 'check_update') return (args.auto && !window.__upd.check) ? { available: false } : window.__upd.offer;
      if (cmd === 'install_update') { if (window.__upd.install === 'refuse') throw "the update's signature is not valid"; return window.__upd.install; }
      const r = await fetch('api/' + cmd, { method: 'POST', headers: { Authorization: 'Bearer ' + tok, 'Content-Type': 'application/json' }, body: JSON.stringify(args) });
      const d = await r.json(); if (!r.ok) throw (d.error || 'error');
      if (cmd === 'status') { d.updates = mode; d.update_check = mode ? window.__upd.check : null; }
      return d; } } }; })(%s);
"""

def calls(page, cmd):
    return page.evaluate("(c) => window.__calls.filter(x => x[0] === c).map(x => x[1])", cmd)

def check_now(page):
    """Settings → Check now (Settings may still be open under an earlier offer)."""
    dlg = page.get_by_role("dialog", name="Settings")
    if not dlg.count():
        page.locator(".side").get_by_role("button", name="Settings").click() if page.locator(".side").get_by_role("button", name="Settings").count() else page.get_by_role("button", name="Settings").first.click()
    dlg.get_by_role("button", name="Check now").click()

def open_vault(page, first):
    if first:
        page.get_by_role("button", name="Continue").click()
        page.get_by_label("New password").fill(PW); page.get_by_label("Repeat password").fill(PW)
        page.get_by_role("button", name="Create encrypted vault").click()
        page.get_by_label("I have saved my recovery key.").check()
        page.get_by_role("button", name="Continue").click()
    else:
        page.get_by_label("Password").fill(PW)
        page.get_by_role("button", name="Unlock", exact=True).click()

try:
    with sync_playwright() as p:
        b = p.chromium.launch()
        errors = []

        # ================================================================ a new vault on a computer: one question at a time
        ctx = b.new_context(); page = ctx.new_page(); page.on("pageerror", lambda e: errors.append(str(e)))
        page.add_init_script(SHELL.replace("d.updates = mode;", "d.updates = mode; d.can_pick = true;") % "'install'")
        page.goto(url)
        open_vault(page, True)
        expect(page.get_by_role("dialog", name="Sync your notes")).to_be_visible()
        page.wait_for_timeout(400)
        check("a new vault asks where to sync first, with nothing behind that question", page.get_by_role("dialog").count() == 1)
        page.get_by_role("button", name="Skip").click()
        ask = page.get_by_role("dialog", name="Check for updates automatically?")
        expect(ask).to_be_visible()
        check("and about updates only after that", page.get_by_role("dialog").count() == 1)
        ask.get_by_role("button", name="Not now").click()
        page.locator("#doc").get_by_role("button", name="New note").click()
        expect(page.get_by_role("dialog", name="Note title")).to_be_visible()
        check("an empty vault on a computer offers a new note itself")
        page.keyboard.press("Escape")
        page.get_by_role("button", name="Lock", exact=True).click()
        ctx.close()

        # ================================================================ iPhone / iPad: nothing
        ctx = b.new_context(); page = ctx.new_page(); page.on("pageerror", lambda e: errors.append(str(e)))
        page.add_init_script(SHELL % "null")
        page.goto(url)
        open_vault(page, False)
        expect(page.get_by_text("No notes yet.")).to_be_visible()
        page.wait_for_timeout(500)
        check("no update question where the app cannot update itself", page.get_by_role("dialog", name="Check for updates automatically?").count() == 0)
        page.get_by_role("button", name="Settings").click()
        expect(page.get_by_role("dialog", name="Settings")).to_be_visible()
        check("no Updates section there either", page.get_by_role("heading", name="Updates").count() == 0)
        check("and nothing asked the network", not calls(page, "check_update"))
        page.get_by_role("button", name="Close settings").click()
        page.get_by_role("button", name="Lock", exact=True).click()
        ctx.close()

        # ================================================================ a computer
        ctx = b.new_context(); page = ctx.new_page(); page.on("pageerror", lambda e: errors.append(str(e)))
        page.add_init_script(SHELL % "'install'")
        page.goto(url)
        open_vault(page, False)
        ask = page.get_by_role("dialog", name="Check for updates automatically?")
        expect(ask).to_be_visible()
        check("after unlocking, the app asks once whether to check for updates")
        check("it says what is sent and what is not", "Nothing about you or your notes is sent" in ask.inner_text() and "internet address" in ask.inner_text())
        check("nothing was checked before the answer", not calls(page, "check_update"))
        ask.get_by_role("button", name="Not now").click()
        expect(ask).to_have_count(0)
        check("'Not now' is saved as no", calls(page, "set_update_check") == [{"on": False}])
        page.wait_for_timeout(400)
        check("and then nothing is checked", not calls(page, "check_update"))

        page.get_by_role("button", name="Settings").click()
        dlg = page.get_by_role("dialog", name="Settings")
        expect(dlg.get_by_role("heading", name="Updates")).to_be_visible()
        sw = dlg.get_by_role("switch", name="Check for updates automatically")
        check("Settings shows the automatic check, off", sw.get_attribute("aria-checked") == "false")
        check("and the version in use", re.search(r"Version \d+\.\d+\.\d+", dlg.inner_text()) is not None)
        window_upd_off = page.evaluate("window.__upd.offer"); page.evaluate("window.__upd.offer = { available: false }")
        dlg.get_by_role("button", name="Check now").click()
        expect(page.get_by_text("CtrlAltNotes is up to date.")).to_be_visible()
        check("Check now works with automatic checks off, and says when there is nothing new", calls(page, "check_update")[-1] == {})
        page.evaluate("(o) => { window.__upd.offer = o; }", window_upd_off)
        sw.click()
        expect(sw).to_have_attribute("aria-checked", "true")
        offer = page.get_by_role("dialog", name="CtrlAltNotes 0.1.0-alpha.99 is available")
        expect(offer).to_be_visible()
        check("turning it on saves it and checks at once", calls(page, "set_update_check")[-1] == {"on": True} and calls(page, "check_update")[-1] == {"auto": True})
        check("the offer never shows text from the feed, which is not signed", "example.com" not in offer.inner_text())
        check("and says the update is checked, the vault locks and the app restarts", "checked before it is installed" in offer.inner_text() and "restarts" in offer.inner_text())
        offer.get_by_role("button", name="Later").click()
        expect(offer).to_have_count(0)
        check("'Later' installs nothing", not calls(page, "install_update"))

        # the same version is not offered again by the scheduled check, but Check now still shows it
        page.evaluate("window.__calls.length = 0")
        check_now(page)
        expect(offer).to_be_visible()
        offer.get_by_role("button", name="Update now").click()
        expect(page.get_by_text("Downloading the update…")).to_be_visible()
        check("'Update now' asks the app to download, check and install", calls(page, "install_update") == [{}])

        # Android, first time: the person must allow installing updates
        page.evaluate("window.__upd.install = { status: 'permission' }")
        check_now(page)
        offer.get_by_role("button", name="Update now").click()
        expect(page.get_by_text("Allow CtrlAltNotes to install updates")).to_be_visible()
        check("Android: says to allow installing updates, then try again")

        # a failed download or a bad signature is reported, nothing else happens
        page.evaluate("window.__upd.install = 'refuse'")
        check_now(page)
        offer.get_by_role("button", name="Update now").click()
        expect(page.get_by_text("the update's signature is not valid")).to_be_visible()
        check("a refused update says why")
        page.get_by_role("button", name="Close settings").click()
        page.get_by_role("button", name="Lock", exact=True).click()

        # ================================================================ links in a note
        # the app opens them in the system's browser; the page itself never goes anywhere
        open_vault(page, False)
        expect(page.locator("#tree")).to_be_visible()
        note = page.evaluate("""() => window.CAN.call('create_note', { title: 'Links',
            body: '[site](https://example.com/a?b=c) [mail](mailto:a@example.com?bcc=x@example.com) [bad](file:///etc/passwd)' })""")["id"]
        page.get_by_role("button", name="Lock", exact=True).click()   # unlocking lists the new note
        open_vault(page, False)
        page.locator("#tree").get_by_text("Links", exact=True).click()
        doc = page.locator("#preview")
        expect(doc.get_by_role("link", name="site")).to_be_visible()
        before = page.url
        doc.get_by_role("link", name="site").click()
        doc.get_by_role("link", name="mail").click()
        page.wait_for_timeout(300)
        check("web and mail links go to the app shell, a mail link with its recipient only",
              calls(page, "open_link") == [{"url": "https://example.com/a?b=c"}, {"url": "mailto:a@example.com"}])
        check("other links are not links", doc.get_by_role("link", name="bad").count() == 0)
        check("and no page opens in the app", page.url == before and len(ctx.pages) == 1)
        page.evaluate("(id) => window.CAN.call('delete_item', { id })", note)
        page.get_by_role("button", name="Lock", exact=True).click()

        # unlocking again does not ask again
        page.evaluate("window.__calls.length = 0")
        open_vault(page, False)
        expect(page.locator("#tree")).to_be_visible()
        page.wait_for_timeout(500)
        check("the question is asked only once", page.get_by_role("dialog", name="Check for updates automatically?").count() == 0)
        page.get_by_role("button", name="Lock", exact=True).click()
        ctx.close()

        # ================================================================ Linux .deb / .rpm: notify
        ctx = b.new_context(); page = ctx.new_page(); page.on("pageerror", lambda e: errors.append(str(e)))
        page.add_init_script(SHELL % "'notify'")
        page.goto(url)
        page.evaluate("window.__upd.check = true")
        open_vault(page, False)
        offer = page.get_by_role("dialog", name="CtrlAltNotes 0.1.0-alpha.99 is available")
        expect(offer).to_be_visible()
        check(".deb / .rpm: the scheduled check offers the download page, not an install",
              offer.get_by_role("button", name="Open download page").count() == 1 and "download page" in offer.inner_text())
        offer.get_by_role("button", name="Open download page").click()
        page.wait_for_timeout(300)
        check("which the app shell opens", calls(page, "install_update") == [{}])
        ctx.close()

        check("no script errors: %r" % errors, not errors)
        b.close()
finally:
    proc.terminate()

# ================================================================ the release feed (scripts/update-feed.py)
# The apps accept only links that start with DOWNLOADS, letter for letter, so the feed must use that
# spelling however GitHub reports the repository's name.
ROOT = pathlib.Path(__file__).resolve().parent.parent
downloads = re.search(r'DOWNLOADS: &str = "([^"]+)"', (ROOT / "crates/update/src/lib.rs").read_text()).group(1)
check("Android accepts the same download address", '"%s"' % downloads in (ROOT / "app/plugins/files/android/src/main/java/FilesPlugin.kt").read_text())
with tempfile.TemporaryDirectory() as dist:
    apk = "CtrlAltNotes_0.1.0-alpha.99_android.apk"
    (pathlib.Path(dist) / apk).write_bytes(b"test")
    (pathlib.Path(dist) / (apk + ".sig")).write_text(base64.b64encode(("trusted comment: timestamp:1\tfile:%s\n" % apk).encode()).decode())
    for repo in ("ctrlaltmg/ctrlaltnotes", "ctrlaltmg/CtrlAltNotes"):
        feed = json.loads(subprocess.run([sys.executable, str(ROOT / "scripts/update-feed.py"), dist, "v0.1.0-alpha.99", repo],
                                         capture_output=True, text=True, check=True).stdout)
        check("the feed for %s links files the apps accept" % repo,
              feed["platforms"]["android"]["url"] == downloads + "v0.1.0-alpha.99/" + apk)
print("\n%d update checks passed" % len(ok))
