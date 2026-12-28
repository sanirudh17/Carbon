"""Pictures of the real windows on the hidden desktop, plus the moments of a menu opening. LOOK=name, CARBON_SET as in quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
L = os.environ.get("LOOK", "dark")
def moments(h, name, box):
    import numpy as np
    out = []; t = time.time()
    while time.time() - t < 0.6: out.append((time.time() - t, shot(h).crop(box)))
    last = np.asarray(out[-1][1]).astype(int); print(name, [(round(a * 1000), round(float(abs(np.asarray(i).astype(int) - last).mean()), 2)) for a, i in out][:24], flush=True)
try:
    start({}); app.stop(); seed(60, 4); start({}); time.sleep(1.5)
    hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(1.0); shot(h, f"l-{L}-overlay.png"); r = wt.RECT(); u.GetWindowRect(wt.HWND(h), ctypes.byref(r)); W, H = (r.right - r.left) / scale(h), (r.bottom - r.top) / scale(h); print("overlay", W, H)
    x, top, bottom = MARGINS = (60, 32, 88); base = H - bottom
    click(h, x + 99, base - 25); time.sleep(0.9); shot(h, f"l-{L}-snippets.png"); key(h, 27); time.sleep(0.5)
    hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(1.2); shot(h, f"l-{L}-library.png"); rr = next(z[3] for z in windows() if z[0] == h); HH = (rr[3] - rr[1]) / scale(h)
    click(h, 1198, HH - 114 + 0); moments(h, "actions menu", (900, 300, 1640, 940)); shot(h, f"l-{L}-menu.png"); key(h, 27); time.sleep(0.5)
    click(h, 1130, 57); moments(h, "app list", (900, 60, 1640, 700)); shot(h, f"l-{L}-list.png"); key(h, 27); time.sleep(0.5)
    click(h, 120, HH - 114); s, _ = wait(lambda: seen("Carbon settings"))
    if s: moments(s, "settings opening", (0, 0, 1200, 900)); shot(s, f"l-{L}-settings.png"); click(s, 60 + 80, 32 + 126); time.sleep(0.8); shot(s, f"l-{L}-appearance.png"); click(s, 60 + 80, 32 + 160); time.sleep(0.8); shot(s, f"l-{L}-shortcuts.png")
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
