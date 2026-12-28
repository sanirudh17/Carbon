"""A picture of a table through the app and into Excel, which stays out of sight, without the clipboard: PIC is one of target/tables. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
os.environ["CARBON_QUIET"] = "1"
import re; from datetime import datetime, timedelta
L = os.environ.get("LOOK", "dark"); X, T = 60, 32
def write(h, words):
    for ch in words: u.PostMessageW(h, 0x102, ord(ch), 0); time.sleep(0.015)
    time.sleep(0.4)
def ctrl(h, vk):
    # The app reads Ctrl from its own keyboard state, so it is set there.
    t = u.GetWindowThreadProcessId(wt.HWND(h), None); me = k32.GetCurrentThreadId(); u.AttachThreadInput(me, t, True); s = (ctypes.c_ubyte * 256)(); u.GetKeyboardState(s); s[0x11] = s[0xA2] = 0x80; u.SetKeyboardState(s); key(h, vk); time.sleep(0.15); s[0x11] = s[0xA2] = 0; u.SetKeyboardState(s); u.AttachThreadInput(me, t, False)
def overlay():
    'The very first one on a desktop nobody is at puts itself away again, as nothing there keeps the keyboard.'
    hotkey(1); wait(lambda: seen("Carbon")); wait(lambda: not seen("Carbon"), 4); time.sleep(0.3); seen("Carbon") or hotkey(1); return wait(lambda: seen("Carbon"))[0]
tall = lambda: next((z[0] for z in windows() if z[1] == "Carbon" and z[2] and z[3][3] - z[3][1] > 900 and z[3][0] > -5000), None)
os.environ["CARBON_OCR"] = str(R / "assets/ocr")
def pick(h):
    'The table of the selected picture, from the menu under "Paste as".'
    ctrl(h, 0x4B); time.sleep(0.5); key(h, 40); time.sleep(0.15); key(h, 39); time.sleep(0.6); shot(h, f"tb-{L}-menu{pick.n}.png"); pick.n += 1
pick.n = 0
def kept(id): x = sql("select table_json from entries where id=?", id)[0][0]; x = x and json.loads(x); return "unread" if x is None else x if x["cells"] else None
def excel(html):
    'What Excel makes of the copy.'
    import win32com.client
    f = DATA / "copy.html"; f.write_text("<html><meta charset=utf-8><body>" + html + "</body></html>", encoding="utf-8")
    xl = win32com.client.DispatchEx("Excel.Application"); xl.DisplayAlerts = False
    try: b = xl.Workbooks.Open(str(f), ReadOnly=True); r = b.Worksheets(1).UsedRange; got = [[r.Cells(y + 1, x + 1).Text for x in range(r.Columns.Count)] for y in range(r.Rows.Count)]; b.Close(False); return got
    finally: xl.Quit()
try:
    PIC = os.environ.get("PIC", "user-terminal"); start({}); app.stop(); seed(3, 1)
    src = R / "target/tables" / f"{PIC}.png"; w, hh = Image.open(src).size; to = DATA / "media/p0.png"; shutil.copy(src, to); sql("update entries set image_width=?, image_height=?, created_at=datetime('now','localtime','+9 seconds') where id='p0'", w, hh)
    # Read wrongly by an older Carbon, which must not count any more.
    sql("update entries set table_json=? where id='p0'", json.dumps({"cells": [["old"] * 5] * 6})); OLD = kept("p0")
    start({}); time.sleep(1); h = overlay(); time.sleep(0.8); pick(h); key(h, 13); got, _ = wait(lambda: kept("p0") != OLD, 20); time.sleep(0.9); shot(h, f"ux-{PIC}.png"); a = kept("p0")["cells"]
    check("an old reading is read again", "old" not in str(a) and (PIC != "user-terminal" or (len(a), len(a[0])) == (6, 2)), a)
    print(len(a), "rows,", {len(r) for r in a}, "columns")
    key(h, 13); B = DATA / "clipboard.jsonl"; wait(B.exists, 6); time.sleep(0.2); c = json.loads(B.read_text(encoding="utf-8").splitlines()[-1]); check("a table was copied", "<table" in (c["html"] or ""), str(c)[:200])
    x = excel(c["html"]); check("Excel has the same rows and columns", x == a, x)
    check("and as plain text too", [len(l.split("\t")) for l in c["text"].splitlines()] == [len(r) for r in a], c["text"][:300])
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
