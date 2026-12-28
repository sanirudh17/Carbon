"""Every Settings page, the snippet window and the menus on the hidden desktop. LOOK=name; ALPHA=1 also puts the library over a made-up desktop."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
from PIL import ImageFilter, ImageEnhance, ImageChops
L = os.environ.get("LOOK", "dark")
def shot4(h):
    r = wt.RECT(); u.GetWindowRect(wt.HWND(h), ctypes.byref(r)); w, hh = r.right - r.left, r.bottom - r.top
    dc = u.GetDC(None); m = g.CreateCompatibleDC(dc); b = g.CreateCompatibleBitmap(dc, w, hh); g.SelectObject(m, b); u.PrintWindow(wt.HWND(h), m, 2)
    head = (wt.DWORD * 10)(40, w, ctypes.c_uint32(-hh).value, 1 | 32 << 16, 0, 0, 0, 0, 0, 0); buf = ctypes.create_string_buffer(w * hh * 4); g.GetDIBits(m, b, 0, hh, buf, head, 0)
    g.DeleteDC(m); g.DeleteObject(b); u.ReleaseDC(None, dc); return Image.frombuffer("RGBA", (w, hh), buf, "raw", "BGRA", 0, 1)
def slide(h, x0, y, x1):
    'Drags a knob and says what the window looks like on the way, before the button is let go.'
    p = lambda x: point(h, x, y); u.PostMessageW(h, 0x200, 0, p(x0)); u.PostMessageW(h, 0x201, 1, p(x0)); time.sleep(0.05); out = []
    for i in range(1, 9): u.PostMessageW(h, 0x200, 1, p(x0 + (x1 - x0) * i / 8)); time.sleep(0.06); out.append(shot(h))
    u.PostMessageW(h, 0x202, 0, p(x1)); time.sleep(0.3); return out
def travel(h, box, vk=40):
    'Where the highlight is while it moves, as the rows of a menu that differ from the end.'
    import numpy as np
    a = np.asarray(shot(h).crop(box)).astype(int); key(h, vk); t = time.time(); seen_ = []
    while time.time() - t < 0.35: seen_.append((time.time() - t, np.asarray(shot(h).crop(box)).astype(int)))
    end = seen_[-1][1]; mid = [round(x * 1000) for x, i in seen_ if abs(i - end).max() > 6 and abs(i - a).max() > 6]; return mid
try:
    start({}); app.stop(); seed(60, 2); start({}); time.sleep(1.5)
    hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(1.0); rr = next(z[3] for z in windows() if z[0] == h); HH = (rr[3] - rr[1]) / scale(h); WW = (rr[2] - rr[0]) / scale(h)
    click(h, 420, 129 + 36 * 4); time.sleep(0.4); shot(h, f"p-{L}-library.png")
    if os.environ.get("ALPHA"): shot4(h).save(OUT / f"p-{L}-alpha.png")
    click(h, WW - 100, HH - 114); time.sleep(0.6); print("actions menu slides at", travel(h, (900, 300, 1640, 940))); shot(h, f"p-{L}-menu.png"); time.sleep(0.2); key(h, 13); time.sleep(0.5); shot(h, f"p-{L}-formats.png"); print("paste-as menu slides at", travel(h, (900, 300, 1640, 940))); key(h, 27); time.sleep(0.3); key(h, 27); time.sleep(0.4)
    click(h, 140, 181); time.sleep(0.6); click(h, WW - 218, 57); time.sleep(0.9); shot(h, f"p-{L}-editor.png")
    for ch in "Reply": u.PostMessageW(h, 0x102, ord(ch), 0); time.sleep(0.02)
    click(h, 500, 300); time.sleep(0.2)
    for ch in "Hi, thanks for writing. I will be back on ": u.PostMessageW(h, 0x102, ord(ch), 0); time.sleep(0.01)
    u.PostMessageW(h, 0x102, ord("{"), 0); time.sleep(0.5); shot(h, f"p-{L}-editor-menu.png"); [key(h, 40) for _ in range(3)]; key(h, 13); time.sleep(0.5); shot(h, f"p-{L}-editor-full.png"); key(h, 27); time.sleep(0.5); key(h, 27); time.sleep(0.4)
    click(h, 120, HH - 114); s, _ = wait(lambda: seen("Carbon settings")); time.sleep(0.9)
    for name, y in (("general", 126), ("appearance", 160), ("rules", 263), ("privacy", 297), ("storage", 330), ("about", 400)): click(s, 140, y); time.sleep(0.7); shot(s, f"p-{L}-{name}.png")
    check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
