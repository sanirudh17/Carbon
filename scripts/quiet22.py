"""Copies from a browser with their page, and a work session that takes them in, with real copies. Nothing is drawn there, and no shortcuts are given out. Runs in a window station of its own, whose clipboard is not the user's. See quiet.py."""
import ctypes, sys, pathlib
_u = ctypes.WinDLL("user32", use_last_error=True); _u.CreateWindowStationW.restype = ctypes.c_void_p; _u.SetProcessWindowStation.argtypes = [ctypes.c_void_p]
theirs = _u.GetClipboardSequenceNumber(); _w = _u.CreateWindowStationW(None, 0, 0x37F, None)
if not _w or not _u.SetProcessWindowStation(_w): sys.exit(f"no window station of our own: {ctypes.get_last_error()}")
_b = ctypes.create_unicode_buffer(200); _u.GetUserObjectInformationW.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p, ctypes.c_ulong, ctypes.c_void_p]; _u.GetUserObjectInformationW(_w, 2, _b, 400, None)
if _b.value.lower() == "winsta0" or not _b.value: sys.exit("still the user's window station")
src = (pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))).replace("app = App(DESK)", f"app = App({_b.value + chr(92)!r} + DESK)")
exec(src); os.environ.pop("CARBON_QUIET", None); print("station", _b.value)
for f, a, r in [(u.OpenClipboard, [wt.HWND], wt.BOOL), (u.SetClipboardData, [wt.UINT, wt.HANDLE], wt.HANDLE), (k32.GlobalAlloc, [wt.UINT, ctypes.c_size_t], wt.HANDLE), (k32.GlobalLock, [wt.HANDLE], ctypes.c_void_p), (k32.GlobalUnlock, [wt.HANDLE], wt.BOOL),
                (u.CreateWindowExW, [wt.DWORD, wt.LPCWSTR, wt.LPCWSTR, wt.DWORD] + [ctypes.c_int] * 4 + [wt.HWND, wt.HMENU, wt.HINSTANCE, ctypes.c_void_p], wt.HWND)]: f.argtypes, f.restype = a, r
def mem(b): h = k32.GlobalAlloc(2, len(b)); p = k32.GlobalLock(h); ctypes.memmove(p, b, len(b)); k32.GlobalUnlock(h); return h
def html(t, page):
    f = f"<html><body><!--StartFragment--><b>{t}</b><!--EndFragment--></body></html>".encode(); head = "Version:0.9\r\nStartHTML:{:010d}\r\nEndHTML:{:010d}\r\nStartFragment:{:010d}\r\nEndFragment:{:010d}\r\nSourceURL:" + page + "\r\n"; n = len(head.format(0, 0, 0, 0))
    return head.format(n, n + len(f), n + f.index(b"<b>"), n + f.index(b"<!--End")).encode() + f + b"\0"
def copy(t, page=None):
    'What an app does on Ctrl+C.'
    for _ in range(50):
        if u.OpenClipboard(own): break
        time.sleep(0.01)
    else: raise RuntimeError("clipboard busy")
    u.EmptyClipboard(); u.SetClipboardData(13, mem(t.encode("utf-16-le") + b"\0\0"))
    if page: u.SetClipboardData(u.RegisterClipboardFormatW("HTML Format"), mem(html(t, page)))
    u.CloseClipboard()
def top(n=1): return [r[0] for r in sql("select text_content from entries order by created_at desc, rowid desc limit ?", n)]
def count(): return sql("select count(*) from entries")[0][0]
def on(**x): p = DATA / "settings.json"; p.write_text(json.dumps(json.loads(p.read_text()) | x))
def gap(s=0.7): time.sleep(s)
try:
    own = u.CreateWindowExW(0, "STATIC", "copier", 0, 0, 0, 10, 10, None, None, None, None)
    on(clip_merge_enabled=False, detect_sensitive_data=True); start({}); time.sleep(1); page = lambda t: sql("select source_url from entries where text_content=?", t); inside = lambda: [r[0] for r in sql("select text_content from entries e join clip_collections c on c.clip_id=e.id where c.collection_id='w' order by c.added_at")]
    copy("a bold idea", "https://x.com/one?s=1"); gap(); check("the page comes along", page("a bold idea") == [("https://x.com/one?s=1",)], page("a bold idea"))
    copy("from a file", "file:///C:/secret.html"); gap(); check("a file on this PC is no page", page("from a file") == [(None,)], page("from a file")); check("no session, so nothing is kept", inside() == [])
    copy("plain"); gap(); check("nor does plain text have one", page("plain") == [(None,)])
    copy("https://jane:pw@example.com/a", "https://jane:pw@example.com/a"); gap(); check("no password in a page", "jane" not in str(sql("select source_url from entries order by rowid desc limit 1")), sql("select source_url from entries order by rowid desc limit 1"))
    app.stop(); sql("insert into collections(id,name,session,recording) values('w','Ideas',1,1)"); start({}); time.sleep(1)
    for n in range(4): copy(f"idea {n}", f"https://x.com/{n}"); gap(0.5)
    copy("a bold idea", "https://x.com/two"); gap(); check("a session takes in every copy in order, an old one too", inside() == ["idea 0", "idea 1", "idea 2", "idea 3", "a bold idea"], inside()); check("copied again elsewhere, it has the new page", page("a bold idea")[-1] == ("https://x.com/two",), page("a bold idea"))
    copy("sk-proj-" + "a1B2c3D4e5F6" * 4); gap(); check("a secret stays out", len(inside()) == 5, inside()[5:]); sql("update collections set recording=0"); copy("after"); gap(); check("and nothing more once it ended", len(inside()) == 5); check("still running", app.alive); app.stop()
finally:
    if app: app.stop()
sys.exit(not ok)
