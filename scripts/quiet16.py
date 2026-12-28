"""ClipMerge with real copies. Nothing is drawn there, and no shortcuts are given out. Runs in a window station of its own, whose clipboard is not the user's. See quiet.py."""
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
def html(t):
    f = f"<html><body><!--StartFragment--><b>{t}</b><!--EndFragment--></body></html>".encode(); head = "Version:0.9\r\nStartHTML:{:010d}\r\nEndHTML:{:010d}\r\nStartFragment:{:010d}\r\nEndFragment:{:010d}\r\n"; n = len(head.format(0, 0, 0, 0))
    return head.format(n, n + len(f), n + f.index(b"<b>"), n + f.index(b"<!--End")).encode() + f + b"\0"
def copy(t, rich=False):
    'What an app does on Ctrl+C.'
    for _ in range(50):
        if u.OpenClipboard(own): break
        time.sleep(0.01)
    else: raise RuntimeError("clipboard busy")
    u.EmptyClipboard(); u.SetClipboardData(13, mem(t.encode("utf-16-le") + b"\0\0"))
    if rich: u.SetClipboardData(u.RegisterClipboardFormatW("HTML Format"), mem(html(t)))
    u.CloseClipboard()
def top(n=1): return [r[0] for r in sql("select text_content from entries order by created_at desc, rowid desc limit ?", n)]
def count(): return sql("select count(*) from entries")[0][0]
def on(**x): p = DATA / "settings.json"; p.write_text(json.dumps(json.loads(p.read_text()) | x))
def gap(s=0.7): time.sleep(s)
try:
    own = u.CreateWindowExW(0, "STATIC", "copier", 0, 0, 0, 10, 10, None, None, None, None)
    on(clip_merge_enabled=False); start({}); time.sleep(1); n = count()
    copy("off one"); gap(); copy("off two"); gap(); check("off: two copies stay two", count() == n + 2 and top(2) == ["off two", "off one"], top(2)); app.stop()
    on(clip_merge_enabled=True, clip_merge_window_ms=1500); start({}); time.sleep(1); n = count()
    copy("first"); gap(); copy("second"); gap(); check("two quick copies become one", count() == n + 1 and top() == ["first\nsecond"], top(2))
    copy("third"); gap(); check("a third joins too", count() == n + 1 and top() == ["first\nsecond\nthird"], top())
    copy("third"); gap(); check("the same words again add nothing", count() == n + 1 and top() == ["first\nsecond\nthird"], top()); time.sleep(1.7)
    copy("slow"); gap(); check("after the time is up it is a new clip", count() == n + 2 and top() == ["slow"], top(2)); time.sleep(1.7)
    copy("https://example.com/a"); gap(); copy("https://example.com/b"); gap(); check("links", top() == ["https://example.com/a\nhttps://example.com/b"], top(2)); time.sleep(1.7)
    copy("fn main() { let x = 1; }"); gap(); copy("struct A { b: u32 }"); gap(); check("code", top() == ["fn main() { let x = 1; }\nstruct A { b: u32 }"], top(2)); time.sleep(1.7)
    copy("bold words", True); gap(); copy("plain words"); gap(); check("formatted from a browser, then plain", top() == ["bold words\nplain words"], top(2)); time.sleep(1.7)
    copy("slow"); gap(); copy("after an old one"); gap(); check("an old clip copied again, then another", top() == ["slow\nafter an old one"], top(3)); time.sleep(1.7)
    m = count(); copy("alone"); gap(); copy("alone"); gap(); check("the same text twice is one clip, once", count() == m + 1 and top() == ["alone"], top(2)); app.stop()
finally:
    if app: app.stop()
sys.exit(not ok)
