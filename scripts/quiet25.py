"""A table in a picture: read, shown, corrected, kept; a picture without one says so. The clipboard is not touched. See quiet.py."""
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
try:
    start({}); app.stop(); seed(6, 2)
    for id, name, secs in (("p0", "grid.png", 9), ("p1", os.environ.get("PLAIN", "not-prose.png"), 5)):
        src = R / "target/tables" / name; w, hh = Image.open(src).size; to = DATA / "media" / f"{id}.png"; shutil.copy(src, to); sql("update entries set image_width=?, image_height=?, created_at=datetime('now','localtime',?) where id=?", w, hh, f"+{secs} seconds", id)
    start({}); time.sleep(1); h = overlay(); time.sleep(0.8); pick(h)
    for _ in range(int(os.environ.get("DOWN", "0"))): key(h, 40); time.sleep(0.1)
    key(h, 13); time.sleep(0.25); shot(h, f"tb-{L}-busy.png"); t = time.time(); got, _ = wait(lambda: kept("p0") != "unread", 20); print("read in", round(time.time() - t + 0.25, 1), "s"); time.sleep(0.8); shot(h, f"tb-{L}-table.png"); a = kept("p0"); check("the table is read and kept", got and len(a["cells"]) > 2, a)
    key(h, 9); time.sleep(0.4); write(h, "Changed"); shot(h, f"tb-{L}-edit.png"); key(h, 13); time.sleep(0.3); key(h, 27); time.sleep(0.4); key(h, 27); time.sleep(0.9); b = kept("p0"); check("a corrected cell is kept", b["cells"][0][0] == "Changed" and b["cells"][1:] == a["cells"][1:], b["cells"][0])
    check("its words are kept too", sql("select length(ocr_text) from entries where id='p0'")[0][0], "")
    key(h, 40); time.sleep(0.4); pick(h)
    for _ in range(int(os.environ.get("DOWN", "0"))): key(h, 40); time.sleep(0.1)
    key(h, 13); got, _ = wait(lambda: kept("p1") != "unread", 20); time.sleep(0.8); shot(h, f"tb-{L}-none.png"); check("a picture without a table says so", got and kept("p1") is None, kept("p1"))
    key(h, 27); time.sleep(0.5); pick(h); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
