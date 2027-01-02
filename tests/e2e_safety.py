# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
"""Browser end-to-end test: nothing typed or drawn is lost, and nothing on screen takes over the
keyboard, when things go wrong or happen at once (a save that fails, another device's change
arriving, a menu used in the middle of typing, leaving the app while drawing). Runs the real UI
against the test host twice, as the desktop app and as the phone app.

Run:  cargo build -p ctrlaltnotes-test-host && python3 tests/e2e_safety.py target/debug/ctrlaltnotes-test-host
"""
import json, os, re, subprocess, sys, tempfile, time, traceback
from playwright.sync_api import sync_playwright, expect
expect.set_options(timeout=5000 * int(os.environ.get("CAN_SLOW_FACTOR", "1")))   # more only on an emulated processor

BIN = sys.argv[1]
PW = "Tangerine Lantern Walrus Quartz 92"
passed, failed = [], []


class Host:
    """A test host and a page on it, with an unlocked vault."""
    def __init__(self, browser, *flags, **ctx):
        self.tmp = tempfile.mkdtemp()
        self.proc = subprocess.Popen([BIN, "--vault", self.tmp + "/vault", *flags], stdout=subprocess.PIPE, text=True,
                                     env={**os.environ, "CTRLALTNOTES_TEST_HOST": "1"})
        self.url = next(m.group(1) for m in (re.search(r"(http://localhost:\d+/#[0-9a-f]{64})", l) for l in self.proc.stdout) if m)
        self.page = browser.new_context(**ctx).new_page()
        self.page.set_default_timeout(8000 * int(os.environ.get("CAN_SLOW_FACTOR", "1")))
        self.errors = []
        self.page.on("pageerror", lambda e: self.errors.append(str(e)))
        self.page.goto(self.url)
        expect(self.page.get_by_role("button", name="Continue")).to_be_visible()
        self.call("create_vault", password=PW)
        self.reload()

    def call(self, cmd, **args):
        return self.page.evaluate("([c, a]) => window.CAN.call(c, a)", [cmd, args])

    def reload(self):
        self.page.goto("about:blank"); self.page.goto(self.url)
        expect(self.page.locator(".shell")).to_be_visible()

    def note(self, title, body="", **more):
        return self.call("create_note", title=title, body=body, **more)["id"]

    def body(self, id):
        return self.call("get_note", id=id)["body"]

    def open(self, title):
        self.page.locator("#tree .row", has_text=title).first.click()
        expect(self.page.get_by_label("Title")).to_have_value(title)

    def answer(self, cmd, reply):
        """Answer `cmd` in place of the host: a dict (JSON) or a string (an error)."""
        bad = isinstance(reply, str)
        self.page.route(f"**/api/{cmd}", lambda r: r.fulfill(status=400 if bad else 200, content_type="application/json",
                                                            body=json.dumps({"error": reply} if bad else reply)))

    def close(self):
        self.proc.terminate(); self.proc.wait()


def case(name):
    def run(f):
        try:
            f(); passed.append(name); print("ok -", name)
        except Exception as e:
            failed.append(name); print("FAILED -", name, "|", str(e).split("\n")[0][:200])
            if os.environ.get("TRACE"): traceback.print_exc()
    return run


# how far the line with the caret is outside the part of the page that can be seen (0: in sight)
HIDDEN = """() => { const t = document.activeElement; if (!t?.matches('.doc textarea')) return 'not writing';
  const x = t.cloneNode(); x.classList.add('twin'); x.value = t.value.slice(0, t.selectionEnd); x.style.width = t.offsetWidth + 'px'; x.style.height = '0'; t.before(x);
  const c = getComputedStyle(x), line = parseFloat(c.lineHeight), y = t.getBoundingClientRect().top + x.scrollHeight - parseFloat(c.paddingBottom) - line - t.scrollTop; x.remove();
  const d = document.getElementById('doc').getBoundingClientRect(), f = t.matches('.ed') ? t.getBoundingClientRect() : d, v = { top: Math.max(d.top, f.top), bottom: Math.min(d.bottom, f.bottom) };
  return Math.round(Math.max(0, v.top - y - 8, y + line - v.bottom - 8)); }"""
LONG = "\n\n".join(f"## Part {i}\n\nThe harbour boats leave at nine and come back in the evening, {i}." for i in range(250))


def desktop(b):
    d = Host(b); pg = d.page
    a, c = d.note("Alpha", "alpha"), d.note("Beta", "beta"); d.reload()
    ed = pg.get_by_label("Markdown", exact=True)

    @case("a long note: indenting all of it is quick, and a drawing saved elsewhere in it moves nothing")
    def _():
        i = d.note("All", LONG); d.reload(); d.open("All"); ta = pg.locator("textarea.ed")
        ta.press("ControlOrMeta+a"); pg.evaluate("() => { window.inputs = 0; document.querySelector('textarea.ed').addEventListener('input', () => { window.inputs++; }); }")
        started = time.time(); pg.get_by_role("button", name="Indent", exact=False).first.click(); took = time.time() - started
        assert pg.evaluate("window.inputs") == 1 and took < 3, (pg.evaluate("window.inputs"), took)
        assert ta.input_value().startswith("  ## Part 0")
        state = "t => [t.selectionStart, Math.round(t.scrollTop)]"
        ta.evaluate("t => { t.setSelectionRange(40, 40); t.scrollTop = 300; }"); was = ta.evaluate(state)
        pg.get_by_role("button", name="Add a drawing").click(); cv = pg.locator("canvas.dcanvas"); expect(cv).to_be_visible(); was = ta.evaluate(state)
        x = cv.bounding_box(); pg.mouse.move(x["x"] + 40, x["y"] + 40); pg.mouse.down(); pg.mouse.move(x["x"] + 140, x["y"] + 90, steps=5); pg.mouse.up()
        pg.wait_for_timeout(1200); now = ta.evaluate(state); assert re.search(r"^k 6 - ", ta.input_value(), re.M) and abs(now[1] - was[1]) < 60, (was, now)

    @case("undo takes back a formatting button, then what was typed before it")
    def _():
        d.note("Undo", "one"); d.reload(); d.open("Undo"); ta = pg.locator("textarea.ed"); ta.press("ControlOrMeta+End"); pg.keyboard.type(" two")
        pg.get_by_role("button", name="Bold", exact=False).first.click(); assert ta.input_value() == "one two**bold**", ta.input_value()
        ta.press("ControlOrMeta+z"); assert ta.input_value() == "one two", ta.input_value()
        ta.press("ControlOrMeta+z"); assert ta.input_value().startswith("one") and len(ta.input_value()) < 7, ta.input_value()
        ta.press("ControlOrMeta+Shift+z"); ta.press("ControlOrMeta+Shift+z"); assert ta.input_value() == "one two**bold**", ta.input_value()

    @case("a long note: the line being written stays in sight, whatever is done to it")
    def _():
        i = d.note("Long", LONG); d.reload(); d.open("Long"); ta = pg.locator("textarea.ed"); keys = pg.keyboard
        at = "(t, f) => { t.focus(); const p = t.value.indexOf('\\n\\n', Math.floor(t.value.length * f)); t.setSelectionRange(p, p); }"
        ta.press("ControlOrMeta+End"); keys.type(" the end"); pg.wait_for_timeout(400); assert pg.evaluate(HIDDEN) == 0
        last = pg.locator("#preview > :last-child").bounding_box(); box = pg.locator("#preview").bounding_box()
        assert last["y"] < box["y"] + box["height"], "the preview follows"
        pg.mouse.move(box["x"] + 50, box["y"] + 100); pg.mouse.wheel(0, -4000); pg.wait_for_timeout(200)
        top = pg.locator("#preview").evaluate("e => e.scrollTop"); keys.type(" more "); pg.wait_for_timeout(400)
        assert abs(pg.locator("#preview").evaluate("e => e.scrollTop") - top) < 3, "a preview scrolled by hand stays"
        assert pg.evaluate(HIDDEN) == 0
        ta.evaluate(at, 0.5); keys.press("ArrowRight"); pg.get_by_role("button", name="Bold", exact=False).first.click(); assert pg.evaluate(HIDDEN) == 0, "after Bold"
        keys.insert_text("a pasted line\n" * 200); assert pg.evaluate(HIDDEN) == 0, "after a long paste"
        ta.evaluate("t => { t.scrollTop = 0 }"); keys.press("ControlOrMeta+z"); assert pg.evaluate(HIDDEN) == 0, "after undo"
        pg.wait_for_timeout(1200); assert d.body(i) == ta.input_value()

    @case("a save that fails keeps the note open instead of dropping the text")
    def _():
        d.open("Alpha"); d.answer("update_note", "disk full")
        ed.fill("typed while the disk is full")
        pg.locator("#tree .row", has_text="Beta").first.click()
        expect(pg.get_by_text("This note could not be saved", exact=True)).to_be_visible(); pg.get_by_role("button", name="Keep it open").click()
        pg.unroute("**/api/update_note")
        expect(ed).to_have_value("typed while the disk is full")
        pg.locator("#tree .row", has_text="Beta").first.click()
        expect(pg.get_by_label("Title")).to_have_value("Beta")
        assert d.body(a) == "typed while the disk is full"

    @case("no screen shows the word null or undefined")
    def _():
        pg.get_by_role("button", name="Settings").click(); box = pg.get_by_role("dialog", name="Settings"); expect(box).to_be_visible()
        assert not re.search(r"\b(null|undefined)\b", pg.locator("body").inner_text())
        box.get_by_role("button", name="Close settings").click()

    @case("a note that can no longer be saved can be left on purpose")
    def _():
        d.open("Alpha"); d.answer("update_note", "this note is locked"); ed.fill("cannot be stored")
        pg.locator("#tree .row", has_text="Beta").first.click(); pg.get_by_role("button", name="Discard changes").click()
        expect(pg.get_by_label("Title")).to_have_value("Beta"); pg.unroute("**/api/update_note")
        assert d.body(a) == "typed while the disk is full", d.body(a)

    @case("nothing closes a note whose text could not be saved")
    def _():
        d.open("Alpha"); d.answer("update_note", "disk full"); ed.fill("still here")
        for f in ("settings.js').then((m) => m.changePassword())", "settings.js').then((m) => m.rotateKey())", f"menus.js').then((m) => m.trashItem('{a}'))", f"attachments.js').then((m) => m.lockNote('{a}'))"):
            pg.evaluate("import('/" + f); expect(pg.locator(".ov")).to_have_count(0)
        expect(ed).to_have_value("still here"); pg.unroute("**/api/update_note"); pg.wait_for_timeout(200)
        pg.evaluate("import('/editor.js').then((m) => m.flush())"); assert d.body(a) == "still here"

    @case("a very long title, or one with a tab, does not stop the note from being saved")
    def _():
        d.open("Beta"); pg.get_by_label("Title").fill("x" * 300 + "\tend"); ed.fill("under a long title")
        pg.wait_for_timeout(1200); assert d.body(c) == "under a long title", d.body(c)
        pg.get_by_label("Title").fill("Beta"); pg.wait_for_timeout(1000)

    @case("pinning a note in the middle of typing keeps what was typed")
    def _():
        d.open("Alpha"); ed.fill("typed, then pinned at once")
        pg.locator(".nbar button").click(); pg.get_by_role("menuitem", name="Pin to top").click(delay=0)
        pg.wait_for_timeout(1200); assert d.body(a) == "typed, then pinned at once", d.body(a)
        expect(ed).to_have_value("typed, then pinned at once")

    @case("trashing the folder of the open note shows the note as trashed")
    def _():
        f = d.call("create_folder", name="Box")["id"]; d.note("Inside", "in", parent=f); d.reload()
        pg.locator("#tree .row", has_text="Box").click(); d.open("Inside")
        pg.locator("#tree .row", has_text="Box").click(button="right"); pg.get_by_role("menuitem", name="Move to trash").click()
        expect(pg.get_by_text("This note is in the trash.")).to_be_visible(timeout=3000)

    @case("emptying the trash leaves the open note on screen")
    def _():
        d.reload(); d.open("Beta"); pg.get_by_role("button", name="Trash", exact=True).click()
        pg.get_by_role("button", name="Empty", exact=True).click()
        pg.locator(".dlg input").fill("DELETE"); pg.get_by_role("button", name="OK").click()
        expect(pg.get_by_text(re.compile("for good"))).to_be_visible(); expect(pg.get_by_label("Title")).to_have_value("Beta", timeout=2000)

    @case("a command that fails says so")
    def _():
        d.reload(); d.answer("create_note", "disk full")
        pg.locator(".sfoot").click(button="right", position={"x": 3, "y": 3}); pg.get_by_role("menuitem", name="New note").click()
        pg.locator(".dlg input").fill("Nope"); pg.get_by_role("button", name="OK").click()
        expect(pg.locator(".toast", has_text="disk full")).to_be_visible(timeout=3000)
        pg.unroute("**/api/create_note")

    @case("too many wrong passwords when changing the password says how long to wait")
    def _():
        d.reload(); d.answer("change_password", "throttled:7")
        pg.get_by_role("button", name="Settings").click(); pg.get_by_role("button", name="Change…").click()
        pg.get_by_label("Current password").fill("x"); pg.get_by_label("New password").fill(PW + "1"); pg.get_by_label("Repeat password").fill(PW + "1")
        pg.get_by_role("button", name="Change", exact=True).click()
        expect(pg.locator(".dlg .err")).to_have_text("Too many attempts. Wait 7s.", timeout=3000)
        pg.unroute("**/api/change_password")

    @case("a linked file with a % in its name does not stop an import")
    def _():
        d.reload()
        r = pg.evaluate("""async () => {
          const f = (n, t) => new File([t], n);
          return window.CANImport.run([f('one.md', '![](100%25.png) and ![](50%25-gone.png)'), f('two.md', 'two')], window.CAN.call, { folder: 'In' }); }""")
        assert r["notes"] == 2 and r["missing"] == 2, r

    @case("a line starting the note with a blank line above is not doubled by the toolbar")
    def _():
        d.reload(); d.open("Beta"); ed.fill("\nabc"); ed.evaluate("t => t.setSelectionRange(0, 0)")
        pg.get_by_role("button", name="Bulleted list").click(); expect(ed).to_have_value("- \nabc", timeout=2000)

    @case("two quick clicks on notes open the last one, even when the first answers late")
    def _():
        d.reload()
        def late(r):
            if json.loads(r.request.post_data)["id"] == a: pg.wait_for_timeout(400)
            r.continue_()
        pg.route("**/api/get_note", late)
        pg.evaluate("([x, y]) => import('/editor.js').then((m) => { m.openNote(x); return m.openNote(y); })", [a, c]); pg.wait_for_timeout(700)
        pg.unroute("**/api/get_note"); expect(pg.get_by_label("Title")).to_have_value("Beta")
        expect(pg.locator("#tree .row.sel")).to_have_text(re.compile("Beta"))

    @case("a file that is ready after another note was opened still lands in its own note")
    def _():
        d.reload(); d.open("Alpha")
        def late(r): pg.wait_for_timeout(500); r.continue_()
        pg.route("**/api/add_attachment", late)
        with pg.expect_file_chooser() as fc: pg.get_by_role("button", name=re.compile("^Attach")).click()
        fc.value.set_files({"name": "late.txt", "mimeType": "text/plain", "buffer": b"hi"})
        d.open("Beta"); pg.wait_for_timeout(1200); pg.unroute("**/api/add_attachment")
        assert "late.txt" in d.body(a) and "late.txt" not in d.body(c), d.body(a)

    @case("files that are ready while a password is being typed leave the keyboard alone")
    def _():
        d.reload(); d.open("Alpha")
        def late(r): pg.wait_for_timeout(500); r.continue_()
        pg.route("**/api/add_attachment", late)
        with pg.expect_file_chooser() as fc: pg.get_by_role("button", name=re.compile("^Attach")).click()
        fc.value.set_files([{"name": n, "mimeType": "text/plain", "buffer": b"hi"} for n in ("one.txt", "two.txt")])
        pg.get_by_role("button", name="Settings").click()
        pg.get_by_role("dialog", name="Settings").get_by_role("button", name="Change…").first.click()
        pw = pg.locator(".ov input[type=password]").first; pw.click()
        for _ in range(16): pg.keyboard.type("x"); pg.wait_for_timeout(100)
        expect(pw).to_have_value("x" * 16); expect(pw).to_be_focused()
        pg.unroute("**/api/add_attachment"); d.reload()
        text = d.body(a); assert "xx" not in text and text.index("[one.txt]") < text.index("[two.txt]"), repr(text)

    @case("attaching more than 20 files says that the rest were left out")
    def _():
        d.reload(); d.open("Beta")
        with pg.expect_file_chooser() as fc: pg.get_by_role("button", name=re.compile("^Attach")).click()
        fc.value.set_files([{"name": f"f{i}.txt", "mimeType": "text/plain", "buffer": b"hi"} for i in range(21)])
        expect(pg.locator(".toast", has_text="Only the first 20")).to_be_visible(timeout=3000)

    @case("locking when the last changes cannot be saved says so")
    def _():
        d.reload(); d.open("Alpha"); d.answer("update_note", "disk full"); ed.fill("lost"); pg.keyboard.press("ControlOrMeta+l")
        expect(pg.locator(".lock .err")).to_have_text(re.compile("could not be saved")); pg.unroute("**/api/update_note")

    @case("no keyboard or web engine learns the recovery key, a shown password or a note's name")
    def _():
        rec = pg.locator(".lock input"); pg.get_by_role("button", name="Use recovery key").click()
        for k, v in {"type": "text", "autocorrect": "off", "autocapitalize": "off", "spellcheck": "false"}.items(): expect(rec).to_have_attribute(k, v)
        pg.get_by_role("button", name="Use password").click()
        left = pg.evaluate("""() => import('/menus.js').then((m) => { m.ask('Title', ''); return [...document.querySelectorAll('.ov input')].map((i) => i.autocomplete); })""")
        assert left == ["off"], left
        pg.keyboard.press("Escape")

    @case("a double Enter on the lock screen counts as one try")
    def _():
        tries = []; pg.on("request", lambda r: tries.append(1) if r.url.endswith("/api/unlock") else None)
        pg.get_by_label("Password").fill("wrong"); pg.locator(".lock form").evaluate("f => { f.requestSubmit(); f.requestSubmit(); }")
        expect(pg.locator(".lock .err")).to_have_text("Could not unlock."); assert len(tries) == 1, tries

    @case("the desktop page has no script errors")
    def _(): assert not d.errors, d.errors
    d.close()


def syncing(b):
    cloud = tempfile.mkdtemp()
    d = Host(b, "--sync-folder", cloud); pg = d.page
    a = d.note("Shared", "first"); d.call("sync_now"); d.reload()
    ed = pg.get_by_label("Markdown", exact=True)
    PULL = {"pushed": 0, "pulled": 1, "conflicts": 0, "errors": 0, "rolled_back": 0, "unchanged": 0, "merged": 0, "purged": 0, "trashed_missing": 0}

    def another_device(body):
        """Another device changes the open note, and the next automatic sync brings it in."""
        d.call("update_note", id=a, body=body); d.answer("sync_now", PULL)
        pg.evaluate("import('/main.js').then((m) => m.doSync(true))"); pg.wait_for_timeout(500); pg.unroute("**/api/sync_now")

    @case("a sync does not take the keyboard from a password field")
    def _():
        d.open("Shared"); pg.get_by_role("button", name="Settings").click(); pg.get_by_role("button", name="Change…").click()
        old = pg.get_by_label("Current password"); expect(old).to_be_focused()
        another_device("changed elsewhere"); expect(old).to_be_focused()
        pg.keyboard.type("secret"); expect(old).to_have_value("secret"); pg.get_by_role("button", name="Cancel").click()

    @case("a sync keeps the caret where it was")
    def _():
        d.reload(); d.open("Shared"); ed.evaluate("t => { t.focus(); t.setSelectionRange(3, 3); }")
        another_device("changed elsewhere again"); expect(ed).to_have_value("changed elsewhere again")
        assert ed.evaluate("t => t.selectionStart") == 3; expect(ed).to_be_focused()

    @case("typing while another device's change arrives keeps both")
    def _():
        d.call("update_note", id=a, body="one\ntwo\nthree\nfour"); d.reload(); d.open("Shared"); ed.fill("ONE\ntwo\nthree\nfour")
        d.call("update_note", id=a, body="one\ntwo\nthree\nFOUR"); pg.wait_for_timeout(1500)
        assert d.body(a) == "ONE\ntwo\nthree\nFOUR", d.body(a); expect(ed).to_have_value("ONE\ntwo\nthree\nFOUR")

    @case("a drawing being drawn survives a change arriving from another device")
    def _():
        pg.get_by_role("button", name="Add a drawing").click(); cv = pg.locator("canvas.dcanvas"); expect(cv).to_be_visible()
        x = cv.bounding_box(); pg.mouse.move(x["x"] + 40, x["y"] + 40); pg.mouse.down(); pg.mouse.move(x["x"] + 140, x["y"] + 90, steps=5); pg.mouse.up()
        pg.wait_for_timeout(1500); another_device(d.body(a) + "\n\nfrom elsewhere")
        pg.get_by_role("button", name="Done").click(); pg.wait_for_timeout(1200)
        t = d.body(a); assert re.search(r"^k 6 - ", t, re.M) and "from elsewhere" in t, t

    def stroke(dy=0):
        x = pg.locator("canvas.dcanvas").bounding_box(); pg.mouse.move(x["x"] + 40, x["y"] + 40 + dy); pg.mouse.down(); pg.mouse.move(x["x"] + 140, x["y"] + 90 + dy, steps=5); pg.mouse.up()

    def start(title):
        n = d.note(title, "start"); d.reload(); d.open(title)
        pg.get_by_role("button", name="Add a drawing").click(); expect(pg.locator("canvas.dcanvas")).to_be_visible(); return n

    def pull(): d.answer("sync_now", PULL); pg.evaluate("import('/main.js').then((m) => m.doSync(true))"); pg.wait_for_timeout(400); pg.unroute("**/api/sync_now")

    @case("a drawing undone to nothing does not take another device's text with it")
    def _():
        n = start("Undone"); pg.wait_for_timeout(1000)
        d.call("update_note", id=n, body=d.body(n) + "\n\nfrom elsewhere"); pull()
        stroke(); pg.wait_for_timeout(1000); pg.get_by_role("button", name="Undo").click(); pg.get_by_role("button", name="Done").click()
        pg.wait_for_timeout(1200); t = d.body(n); assert "from elsewhere" in t and "```" not in t, t

    @case("drawing goes on after another device deletes the note, trashes it or removes the drawing")
    def _():
        for how in ("deleted", "trashed", "removed"):
            n = start("Pad " + how); stroke(); pg.wait_for_timeout(1000); pull()
            if how == "removed": d.call("update_note", id=n, body="start\n\nother text")
            else: d.call("trash_item", id=n)
            if how == "deleted": d.call("delete_forever", id=n)
            pull(); stroke(60); pg.wait_for_timeout(1000); stroke(120); pg.get_by_role("button", name="Done").click(); pg.wait_for_timeout(1200)
            found = [x for x in d.call("tree")["notes"] if x["title"] == "Pad " + how]; assert len(found) == 1, (how, found)
            t = d.body(found[0]["id"]); assert len(re.findall(r"^k 6 - ", t, re.M)) == 3, (how, t)

    @case("a sync leaves the title alone while it is being written")
    def _():
        d.reload(); d.open("Shared"); ti = pg.get_by_label("Title"); ti.click(); ti.fill("Plan "); pg.wait_for_timeout(1000)
        another_device("text from elsewhere"); expect(ti).to_be_focused(); pg.keyboard.type("B"); expect(ti).to_have_value("Plan B")
        ed.click(); expect(ed).to_have_value("text from elsewhere"); expect(ti).to_have_value("Plan B")
        ti.fill("Shared"); pg.wait_for_timeout(1000)

    @case("a note deleted on another device closes, and typing never breaks")
    def _():
        d.reload(); d.open("Shared"); d.call("trash_item", id=a); d.call("delete_forever", id=a)
        d.answer("sync_now", PULL); pg.evaluate("import('/main.js').then((m) => m.doSync(true))")
        expect(pg.locator("#doc .empty")).to_be_visible(timeout=3000); pg.unroute("**/api/sync_now"); assert not d.errors, d.errors
    d.close()


def updating(b):
    d = Host(b); pg = d.page; d.note("Memo", "memo"); d.reload(); d.open("Memo")

    @case("an update offered while typing is not accepted by the next key")
    def _():
        calls = []; pg.route("**/api/install_update", lambda r: (calls.append(1), r.fulfill(status=200, content_type="application/json", body="{}")))
        d.answer("check_update", {"available": True, "version": "9.9.9"})
        pg.get_by_label("Markdown", exact=True).focus()
        pg.evaluate("Promise.all([import('/core.js'), import('/updates.js')]).then(([c, u]) => { c.S.updates = 'install'; u.check(true); })")
        expect(pg.locator(".dlg")).to_be_visible(); pg.keyboard.press("Space"); pg.keyboard.press("Enter"); pg.wait_for_timeout(300)
        assert not calls
    d.close()


def phone(b):
    d = Host(b, "--phone", viewport={"width": 390, "height": 844}, is_mobile=True, has_touch=True); pg = d.page
    a = d.note("Pocket", "hello"); lk = d.note("Sealed", "secret"); d.call("lock_note", id=lk, password=PW)
    d.call("set_settings", start_note="last"); d.reload()
    pg.evaluate("localStorage.setItem('can.swiped', '1')")
    openid = lambda i: pg.evaluate("(i) => import('/editor.js').then((m) => m.openNote(i))", i)

    @case("phone: tapping into a long paragraph keeps the page there, and the line stays above the bar")
    def _():
        i = d.note("Lines", "\n".join(f"line {k}" for k in range(1200))); openid(i); expect(pg.locator(".lpb")).to_have_count(1)
        pg.evaluate("() => { const e = document.getElementById('doc'); e.scrollTop = e.scrollHeight / 3; }"); pg.touchscreen.tap(150, 500)
        expect(pg.locator("textarea.lped")).to_be_focused(); assert pg.evaluate(HIDDEN) == 0, "after the tap"
        top = pg.evaluate("document.getElementById('doc').scrollTop"); assert top > 500, top
        pg.keyboard.type("abc"); assert pg.evaluate(HIDDEN) == 0, "typing"
        assert abs(pg.evaluate("document.getElementById('doc').scrollTop") - top) < 60, "the page does not jump"
        pg.keyboard.insert_text("pasted\n" * 100); assert pg.evaluate(HIDDEN) == 0, "after a long paste"
        pg.evaluate("() => { const t = document.activeElement, p = t.value.indexOf('line 700'); t.setSelectionRange(p, p); }"); pg.keyboard.type("HERE ")
        bar = pg.locator(".tbar").bounding_box(); page = pg.locator("#doc").bounding_box(); assert page["y"] + page["height"] <= bar["y"] + 1, "the page ends above the bar"
        pg.get_by_role("button", name="Done").click(); expect(pg.locator(".lpb")).to_have_count(1); pg.wait_for_timeout(300)
        seen = pg.evaluate("""() => { const w = document.createTreeWalker(document.querySelector('.lp'), 4); let n; while ((n = w.nextNode())) { const k = n.data.indexOf('HERE'); if (k >= 0) { const r = document.createRange(); r.setStart(n, k); r.setEnd(n, k + 4); return r.getBoundingClientRect().top; } } return null; }""")
        assert seen is not None and page["y"] < seen < 844, ("after Done", seen)

    @case("phone on its side, formatted editing off: the line being written stays in sight")
    def _():
        formatted = lambda on: pg.evaluate("(on) => import('/core.js').then(c => { c.S.set.live_preview = on; })", on)
        i = d.note("Low", LONG); formatted(False); pg.set_viewport_size({"width": 700, "height": 290}); openid(i)
        ta = pg.locator("textarea.ed"); ta.tap(); ta.press("ControlOrMeta+End"); pg.keyboard.type("the end")
        assert pg.evaluate(HIDDEN) == 0, pg.evaluate(HIDDEN)
        formatted(True); pg.set_viewport_size({"width": 390, "height": 844})

    @case("phone: a screen reader or a keyboard can start writing in an empty note")
    def _():
        e = d.note("Empty", ""); openid(e); expect(pg.get_by_label("Title")).to_have_value("Empty")
        pg.get_by_role("button", name="Write in Markdown…").press("Enter"); pg.keyboard.type("first words"); pg.wait_for_timeout(1200)
        assert d.body(e) == "first words", d.body(e)

    @case("phone: a drawing is saved when the app is left before pressing Done")
    def _():
        openid(a); expect(pg.get_by_label("Title")).to_have_value("Pocket")
        pg.locator(".lpb").tap(); pg.get_by_role("button", name="Add a drawing").click()
        cv = pg.locator("canvas.dcanvas"); expect(cv).to_be_visible(); x = cv.bounding_box()
        pg.mouse.move(x["x"] + 40, x["y"] + 40); pg.mouse.down(); pg.mouse.move(x["x"] + 140, x["y"] + 90, steps=5); pg.mouse.up()
        pg.evaluate("import('/editor.js').then((m) => m.flush())"); pg.wait_for_timeout(400)
        assert re.search(r"^k 6 - ", d.body(a), re.M), d.body(a)
        pg.get_by_role("button", name="Undo", exact=True).click(); pg.locator(".ddone").click(); pg.wait_for_timeout(1200)
        assert d.body(a) == "hello", repr(d.body(a))

    @case("phone: a locked note does not open with its field focused (iOS would ignore the next tap)")
    def _():
        openid(lk); expect(pg.get_by_label("Note password")).to_be_visible(); pg.wait_for_timeout(200)
        assert pg.evaluate("document.activeElement === document.body")

    @case("phone: nor does the plain Markdown editor")
    def _():
        d.call("set_settings", live_preview=False); d.reload(); openid(a); pg.wait_for_timeout(300)
        assert pg.evaluate("document.activeElement === document.body"); d.call("set_settings", live_preview=True)

    @case("phone: closing the import screen ends the file picker's exception to locking")
    def _():
        d.reload(); seen = []
        pg.on("request", lambda r: seen.append(r.post_data) if r.url.endswith("/api/system_sheet") else None)
        pg.evaluate("import('/extras.js').then((m) => m.importNotes())")
        with pg.expect_file_chooser() as fc: pg.get_by_role("button", name="Choose files…").click()
        fc.value.set_files({"name": "a.md", "mimeType": "text/markdown", "buffer": b"hi"}); expect(pg.get_by_text(re.compile("Imported 1"))).to_be_visible()
        assert seen and json.loads(seen[-1])["open"] is False, seen

    @case("phone: Settings offers no export the phone cannot do")
    def _():
        d.reload(); pg.evaluate("import('/settings.js').then((m) => m.openSettings())"); expect(pg.get_by_text("Import notes")).to_be_visible()
        assert pg.get_by_role("button", name="Export…").count() == 0

    @case("phone: without a fingerprint or face set up, Settings does not offer to use one")
    def _():
        d.reload(); pg.evaluate("import('/settings.js').then((m) => m.openSettings())")
        row = pg.locator(".srow", has_text="fingerprint unlock"); expect(row).to_contain_text("Not available on this device"); expect(row.get_by_role("button")).to_have_count(0)

    @case("phone: a long list of folders to move a note to stays on the screen")
    def _():
        for i in range(40): d.call("create_folder", name=f"Folder {i:02}")
        d.reload(); pg.evaluate("Promise.all([import('/core.js'), import('/menus.js')]).then(([c, m]) => m.moveMenu(20, 300, c.S.tree.notes[0]))")
        expect(pg.locator(".menu")).to_be_visible(); last = pg.locator(".menu button").last; last.scroll_into_view_if_needed()
        x = last.bounding_box(); assert x["y"] + x["height"] <= 844, x

    @case("the phone page has no script errors")
    def _(): assert not d.errors, d.errors
    d.close()


with sync_playwright() as p:
    b = p.chromium.launch()
    for part in (desktop, syncing, updating, phone):
        if len(sys.argv) < 3 or part.__name__ in sys.argv[2:]: part(b)
    b.close()
print(f"{len(passed)} safety checks passed" + (f", {len(failed)} FAILED" if failed else ""))
sys.exit(1 if failed else 0)
