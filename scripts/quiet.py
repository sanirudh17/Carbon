"""Runs the real app on a desktop of its own that nobody sees: no focus, mouse, keyboard or clipboard is taken.
Windows are opened with posted messages; the clicks and keys go straight to the app's window. Own data folder."""
import ctypes, json, os, pathlib, shutil, sqlite3, sys, time
from ctypes import wintypes as wt
from PIL import Image, ImageDraw
os.environ["CARBON_QUIET"] = "1"  # the clipboard is the user's: neither written nor read
sys.stdout.reconfigure(encoding="utf-8", errors="replace")
R = pathlib.Path(__file__).resolve().parent.parent; DESK = "CarbonQuiet" + os.environ.get("QUIET", ""); DATA = R / ("target/quiet-data" + os.environ.get("QUIET", "")); OUT = R / "target/live"; OUT.mkdir(parents=True, exist_ok=True)
EXE = pathlib.Path(os.environ.get("CARBON_EXE", R / "target/debug/carbon.exe"))
u, k32, g = ctypes.windll.user32, ctypes.windll.kernel32, ctypes.windll.gdi32
u.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
for f, a, r in [(u.CreateDesktopW, [wt.LPCWSTR, wt.LPCWSTR, ctypes.c_void_p, wt.DWORD, wt.DWORD, ctypes.c_void_p], wt.HANDLE), (u.SetThreadDesktop, [wt.HANDLE], wt.BOOL), (u.CloseDesktop, [wt.HANDLE], wt.BOOL),
                (u.PostMessageW, [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM], wt.BOOL), (u.FindWindowExW, [wt.HWND, wt.HWND, wt.LPCWSTR, wt.LPCWSTR], wt.HWND),
                (u.SendMessageTimeoutW, [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM, wt.UINT, wt.UINT, ctypes.c_void_p], wt.LPARAM), (u.PrintWindow, [wt.HWND, wt.HDC, wt.UINT], wt.BOOL), (u.GetDC, [wt.HWND], wt.HDC), (u.ReleaseDC, [wt.HWND, wt.HDC], ctypes.c_int),
                (g.CreateCompatibleDC, [wt.HDC], wt.HDC), (g.CreateCompatibleBitmap, [wt.HDC, ctypes.c_int, ctypes.c_int], wt.HBITMAP), (g.SelectObject, [wt.HDC, wt.HGDIOBJ], wt.HGDIOBJ), (g.GetDIBits, [wt.HDC, wt.HBITMAP, wt.UINT, wt.UINT, ctypes.c_void_p, ctypes.c_void_p, wt.UINT], ctypes.c_int), (g.DeleteObject, [wt.HGDIOBJ], wt.BOOL), (g.DeleteDC, [wt.HDC], wt.BOOL)]:
    f.argtypes, f.restype = a, r
class SI(ctypes.Structure): _fields_ = [("cb", wt.DWORD), ("r", wt.LPWSTR), ("desk", wt.LPWSTR), ("title", wt.LPWSTR)] + [(n, wt.DWORD) for n in ("x", "y", "xs", "ys", "xc", "yc", "fill", "flags")] + [("show", wt.WORD), ("cb2", wt.WORD), ("r2", ctypes.c_void_p), ("i", wt.HANDLE), ("o", wt.HANDLE), ("e", wt.HANDLE)]
class PI(ctypes.Structure): _fields_ = [("p", wt.HANDLE), ("t", wt.HANDLE), ("pid", wt.DWORD), ("tid", wt.DWORD)]
class App:
    def __init__(s, desk):
        si, s.pi = SI(), PI(); si.cb, si.desk = ctypes.sizeof(si), desk; os.environ["CARBON_DATA"] = str(DATA)
        if not k32.CreateProcessW(str(EXE), None, None, None, False, 0x08000000, None, str(R), ctypes.byref(si), ctypes.byref(s.pi)): raise ctypes.WinError()
    alive = property(lambda s: k32.WaitForSingleObject(wt.HANDLE(s.pi.p), 0) == 258)
    def stop(s): k32.TerminateProcess(wt.HANDLE(s.pi.p), 0); k32.WaitForSingleObject(wt.HANDLE(s.pi.p), 5000)
def windows():
    out = []
    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def each(h, _):
        pid = wt.DWORD(); u.GetWindowThreadProcessId(wt.HWND(h), ctypes.byref(pid))
        if pid.value == app.pi.pid:
            b = ctypes.create_unicode_buffer(100); u.GetWindowTextW(wt.HWND(h), b, 100); r = wt.RECT(); u.GetWindowRect(wt.HWND(h), ctypes.byref(r)); out.append((h, b.value, bool(u.IsWindowVisible(wt.HWND(h))), (r.left, r.top, r.right, r.bottom)))
        return True
    u.EnumDesktopWindows(None, each, 0); return out
def seen(title, big=300): return next((h for h, t, v, r in windows() if v and t == title and r[2] - r[0] > big and r[0] > -5000), None)  # further out, the overlay is being made ready
def wait(f, sec=6):
    t = time.time()
    while not (x := f()) and time.time() - t < sec: time.sleep(0.004)
    return x, (time.time() - t) * 1000
def hotkey(n):
    'What Windows posts when registered shortcut n is pressed.'
    h = None
    while h := u.FindWindowExW(wt.HWND(-3), h, "RuneGlobalShortcuts", None):
        pid = wt.DWORD(); u.GetWindowThreadProcessId(h, ctypes.byref(pid))
        if pid.value == app.pi.pid: u.PostMessageW(h, 0x312, n, 0); return True
def shot(h, name=None):
    r = wt.RECT(); u.GetWindowRect(wt.HWND(h), ctypes.byref(r)); w, hh = r.right - r.left, r.bottom - r.top
    dc = u.GetDC(None); m = g.CreateCompatibleDC(dc); b = g.CreateCompatibleBitmap(dc, w, hh); g.SelectObject(m, b); u.PrintWindow(wt.HWND(h), m, 2)
    head = (wt.DWORD * 10)(40, w, ctypes.c_uint32(-hh).value, 1 | 32 << 16, 0, 0, 0, 0, 0, 0); buf = ctypes.create_string_buffer(w * hh * 4); g.GetDIBits(m, b, 0, hh, buf, head, 0)
    g.DeleteDC(m); g.DeleteObject(b); u.ReleaseDC(None, dc); i = Image.frombuffer("RGB", (w, hh), buf, "raw", "BGRX", 0, 1)
    if name: i.save(OUT / name)
    return i
def scale(h): return u.GetDpiForWindow(wt.HWND(h)) / 96
def point(h, x, y): k = scale(h); return int(round(y * k)) << 16 | int(round(x * k)) & 0xffff
def click(h, x, y, right=False):
    'In points from the corner of the window, shadow margin included.'
    p = point(h, x, y); a, b = (0x204, 0x205) if right else (0x201, 0x202)
    u.PostMessageW(h, 0x200, 0, p); time.sleep(0.03); u.PostMessageW(h, a, 2 if right else 1, p); u.PostMessageW(h, b, 0, p)
def key(h, vk): sc = u.MapVirtualKeyW(vk, 0); e = 0x1000000 if vk in (37, 38, 39, 40, 46) else 0; u.PostMessageW(h, 0x100, vk, 1 | sc << 16 | e); time.sleep(0.02); u.PostMessageW(h, 0x101, vk, 0xC0000001 | sc << 16 | e)
def stall(h, sec):
    'The longest the window took to answer over a while, in ms.'
    worst, end, x = 0, time.time() + sec, ctypes.c_size_t()
    while time.time() < end: t = time.time(); u.SendMessageTimeoutW(h, 0, 0, 0, 0, 5000, ctypes.byref(x)); worst = max(worst, time.time() - t); time.sleep(0.002)
    return worst * 1000
def sql(q, *a):
    c = sqlite3.connect(DATA / "carbon_history.db", timeout=5)
    try: r = c.execute(q, a).fetchall(); c.commit(); return r
    finally: c.close()
ok = True
def check(name, good, info=""):
    global ok; ok &= bool(good); print(("PASS " if good else "FAIL ") + name, info, flush=True)
def seed(texts=2000, pictures=8):
    media = DATA / "media"; media.mkdir(exist_ok=True)
    c = sqlite3.connect(DATA / "carbon_history.db", timeout=5)
    c.executemany("insert into entries(id,content_type,title,text_content,source_app,created_at,file_size) values(?,?,?,?,?,datetime('now','localtime',?),?)", [(f"t{n}", "text", f"Note {n} about rune", f"Note {n} about rune.\n" + "Some words that fill the page. " * 20, "notepad.exe", f"-{(n + 60) * (1 if time.localtime().tm_hour > 1 else 0.01):.2f} minutes", 600) for n in range(texts)])
    for n in range(pictures):
        i = Image.effect_noise((2560, 1440), 40 + n * 8).convert("RGB"); d = ImageDraw.Draw(i); d.rectangle((200, 200, 2360, 1240), fill=(40 + n * 24, 200 - n * 20, 90 + n * 10)); p = media / f"p{n}.png"; i.save(p, compress_level=1)
        c.execute("insert into entries(id,content_type,title,image_path,image_width,image_height,source_app,created_at,file_size) values(?,?,?,?,?,?,?,datetime('now','localtime',?),?)", (f"p{n}", "image", "Image", str(p), 2560, 1440, "snippingtool.exe", f"-{(n + 1) * (1 if time.localtime().tm_hour > 1 else 0.02):.2f} minutes", p.stat().st_size))
    c.execute("insert into collections(id,name,color) values('c1','Quiet','#93abff')"); c.commit(); c.close()
def start(settings):
    global app; app = App(DESK); wait(lambda: any(t == "Carbon" for _, t, _, _ in windows()), 8); time.sleep(0.8)
app = None; shutil.rmtree(DATA, ignore_errors=True); DATA.mkdir(parents=True)
(DATA / "settings.json").write_text(json.dumps({"quick_hotkey": "Ctrl+Alt+Shift+F9", "enlarged_hotkey": "Ctrl+Alt+Shift+F10", "theme": "dark"} | json.loads(os.environ.get("CARBON_SET", "{}"))))
desk = u.CreateDesktopW(DESK, None, None, 0, 0x10000000, None)
if not desk or not u.SetThreadDesktop(desk): raise ctypes.WinError()
