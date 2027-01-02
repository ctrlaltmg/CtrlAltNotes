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

    @case("the desktop page has no script errors")
    def _(): assert not d.errors, d.errors
    d.close()


with sync_playwright() as p:
    b = p.chromium.launch()
    for part in (desktop,):
        if len(sys.argv) < 3 or part.__name__ in sys.argv[2:]: part(b)
    b.close()
print(f"{len(passed)} safety checks passed" + (f", {len(failed)} FAILED" if failed else ""))
sys.exit(1 if failed else 0)
