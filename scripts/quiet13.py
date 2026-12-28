"""The newer things in the real windows: names, typos, filters, undo, the syntax card, a time for a type. See quiet.py. LOOK names the pictures."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
L = os.environ.get("LOOK", "dark"); X, T, B = 60, 32, 88
def write(h, words):
    for ch in words: u.PostMessageW(h, 0x102, ord(ch), 0); time.sleep(0.015)
    time.sleep(0.4)
def clear(h): [key(h, 8) for _ in range(16)]; time.sleep(0.3)
try:
    start({}); app.stop(); seed(60, 3)
    sql("insert into entries(id,content_type,title,text_content,source_app,created_at,file_size,is_pinned) values('inv','text','Invoice for the hotel in Lisbon','Invoice for the hotel in Lisbon, two nights in May.','chrome.exe',datetime('now','localtime','+1 second'),51,1)")
    sql("insert into clip_collections(clip_id,collection_id) values('inv','c1')")
    # On a bare desktop Windows loads its text input bar at the first field, which takes the keyboard once.
    start({}); time.sleep(1.2); hotkey(1); wait(lambda: seen("Carbon")); wait(lambda: not seen("Carbon"), 5); time.sleep(0.4); seen("Carbon") or hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(0.9); shot(h, f"n-{L}-base.png")
    key(h, 0x71); time.sleep(0.5); shot(h, f"n-{L}-rename.png"); write(h, "Trip money"); key(h, 13); time.sleep(0.6)
    check("F2 renames", sql("select name from entries where id='inv'") == [("Trip money",)], sql("select name,title from entries where id='inv'"))
    write(h, "trip money"); shot(h, f"n-{L}-named.png"); clear(h); write(h, "invioce"); shot(h, f"n-{L}-typo.png"); clear(h)
    write(h, "type:text from:chrome is:starred hotel"); shot(h, f"n-{L}-filters.png"); [key(h, 8) for _ in range(40)]; time.sleep(0.4); key(h, 46); time.sleep(0.6); shot(h, f"n-{L}-deleted.png")
    check("Delete deletes the filtered clip", sql("select count(*) from entries where id='inv'") == [(0,)])
    r = wt.RECT(); u.GetWindowRect(wt.HWND(h), ctypes.byref(r)); W, H = (r.right - r.left) / scale(h), (r.bottom - r.top) / scale(h)
    click(h, W / 2 + 8, H - B - float(os.environ.get("UP", 64))); time.sleep(0.5)
    back = sql("select name,is_pinned from entries where id='inv'"); check("Undo brings it back with its name and star", back == [("Trip money", 1)], back)
    check("and into its collection", sql("select collection_id from clip_collections where clip_id='inv'") == [("c1",)]); shot(h, f"n-{L}-back.png"); clear(h); [key(h, 8) for _ in range(20)]; time.sleep(0.3)
    hx, hy = X + 750 - float(os.environ.get("HX", 111)), T + 24
    u.PostMessageW(h, 0x200, 0, point(h, hx, hy)); time.sleep(0.7); shot(h, f"n-{L}-help.png"); u.PostMessageW(h, 0x200, 0, point(h, X + 200, T + 300)); time.sleep(0.4)
    click(h, hx, hy); time.sleep(0.5); u.PostMessageW(h, 0x200, 0, point(h, X + 200, T + 300)); time.sleep(0.4); shot(h, f"n-{L}-held.png"); key(h, 27); time.sleep(0.4); check("Escape closes only the card", seen("Carbon")); key(h, 27); time.sleep(0.4)
    hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(1.2); u.PostMessageW(h, 0x200, 0, point(h, 0, 0)); shot(h, f"n-{L}-library.png")
    r = wt.RECT(); u.GetWindowRect(wt.HWND(h), ctypes.byref(r)); W, H = (r.right - r.left) / scale(h), (r.bottom - r.top) / scale(h)
    click(h, 1198, H - 114); time.sleep(0.8); shot(h, f"n-{L}-menu.png"); key(h, 27); time.sleep(0.3); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
