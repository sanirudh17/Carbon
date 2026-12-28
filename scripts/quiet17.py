"""Save as a file through Windows' own dialog, and hiding every window from screen sharing. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
u.SendMessageTimeoutW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, ctypes.c_void_p, wt.UINT, wt.UINT, ctypes.c_void_p]
def cls(h): b = ctypes.create_unicode_buffer(80); u.GetClassNameW(wt.HWND(h), b, 80); return b.value
def dialog(): return next((h for h, t, v, r in windows() if v and cls(h) == "#32770"), None)
def text(h, new=None):
    x = ctypes.c_size_t(); b = ctypes.create_unicode_buffer(new or "", 400); u.SendMessageTimeoutW(h, 12 if new else 13, 0 if new else 400, b, 0, 3000, ctypes.byref(x)); return b.value
def edit(d):
    out = []
    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def each(h, _): out.append(h) if cls(h) == "Edit" and u.IsWindowVisible(wt.HWND(h)) else None; return True
    u.EnumChildWindows(wt.HWND(d), each, 0); return out[0] if out else None
def shield():
    out = {}
    for h, t, v, r in windows():
        if v and t in ("Carbon", "Carbon settings"): a = wt.DWORD(); u.GetWindowDisplayAffinity(wt.HWND(h), ctypes.byref(a)); u.IsWindowVisible(wt.HWND(h)) and out.__setitem__(f"{t} {r[2] - r[0]}", a.value)  # Windows says 0 for one that is put away
        if False: out[f"{t} {r[2] - r[0]}"] = a.value
    return out
u.GetDlgItem.restype = wt.HWND
FILES = DATA / "saved"; FILES.mkdir()
def save(row, down, name):  # More is the last but one, and saving is on its page
    click(h, 420, row, right=True); time.sleep(0.4)
    key(h, 38); time.sleep(0.05); key(h, 38); time.sleep(0.1); shot(h, f"n-{name}-a.png"); key(h, 13); time.sleep(0.4); shot(h, f"n-{name}-b.png")
    for _ in range(down): key(h, 40); time.sleep(0.04)
    key(h, 13); d, _ = wait(dialog, 6)
    if not d: check(f"the dialog opens for {name}", False); shot(h, "n-save.png"); return None, ""
    e, _ = wait(lambda: edit(d), 4); time.sleep(0.6); offered = text(e); u.PostMessageW(e, 0xB1, 0, -1); [u.PostMessageW(e, 0x102, ord(c), 0) for c in str(FILES / name)]; time.sleep(0.5)
    # A path the dialog didn't take would put the file among the user's own.
    if text(e) != str(FILES / name): check("the dialog takes the path", False, text(e)); u.PostMessageW(d, 0x10, 0, 0); return None, offered
    u.PostMessageW(u.GetDlgItem(wt.HWND(d), 1), 0xF5, 0, 0); wait(lambda: not dialog(), 5); time.sleep(0.6)
    f = next(iter(FILES.glob(name + "*")), None); return f, offered
try:
    start({}); app.stop(); seed(20, 2); start({}); time.sleep(2.5); hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(1.0)
    f, offered = save(129 + 36 * 2, 2, "note"); check("a text clip is saved whole", f and f.read_text(encoding="utf-8").strip() == sql("select text_content from entries where id='t0'")[0][0].strip(), (f and f.name, offered))
    f, offered = save(129, 1, "picture"); check("a picture is saved as it was", f and f.read_bytes() == (DATA / "media/p0.png").read_bytes(), (f and f.name, offered))
    check("nothing is hidden at first", not any(shield().values()), shield()); r = next(z[3] for z in windows() if z[0] == h); H = (r[3] - r[1]) / scale(h)
    click(h, 120, H - 114); s, _ = wait(lambda: seen("Carbon settings")); time.sleep(0.8); click(s, 140, 32 + 92 + 5 * 33.6); time.sleep(0.8)
    x, y = 60 + 826, 32 + 328
    click(s, x, y); time.sleep(0.8); shot(s, "n-hide.png"); hotkey(1); time.sleep(0.6); check("switched on, every window is hidden from sharing", shield() and all(v == 17 for v in shield().values()), shield())
    check("and it is remembered", json.loads((DATA / "settings.json").read_text()).get("hide_from_capture") is True); app.stop(); start({}); time.sleep(2.5); hotkey(1); time.sleep(0.8); check("also after a restart", shield() and all(v == 17 for v in shield().values()), shield())
    hotkey(1); time.sleep(0.4); hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(0.8); click(h, 120, H - 114); s, _ = wait(lambda: seen("Carbon settings")); time.sleep(0.8); click(s, 140, 32 + 92 + 5 * 33.6); time.sleep(0.8); click(s, x, y); time.sleep(0.8)
    check("switched off, all are seen again", not any(shield().values()), shield()); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
