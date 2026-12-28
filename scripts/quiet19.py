"""The words of every small button in Settings, by pixels, and the color mixer at the bottom of the page. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
import numpy as np
L = os.environ.get("LOOK", "dark"); X, T, B = 60, 32, 88
def wheel(h, x, y, n):
    r = wt.RECT(); u.GetWindowRect(wt.HWND(h), ctypes.byref(r)); k = scale(h); p = (int(r.top + y * k) & 0xffff) << 16 | (int(r.left + x * k) & 0xffff)
    u.PostMessageW(h, 0x200, 0, point(h, x, y))
    for _ in range(abs(n)): u.PostMessageW(h, 0x20A, ((-120 if n > 0 else 120) & 0xffff) << 16, p); time.sleep(0.03)
def grey(h, name): time.sleep(0.5); return np.asarray(shot(h, name).convert("L")).astype(int)
try:
    start({}); app.stop(); seed(20, 1); start({}); time.sleep(1.2)
    hotkey(1); o, _ = wait(lambda: seen("Carbon")); time.sleep(0.5); key(o, 27); wait(lambda: not seen("Carbon"), 5); time.sleep(0.4)
    hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(1.2); r = next(z[3] for z in windows() if z[0] == h); H = (r[3] - r[1]) / scale(h)
    click(h, 120, H - 114); s, _ = wait(lambda: seen("Carbon settings")); check("settings open", s); time.sleep(0.8); k = scale(s)
    r = next(z[3] for z in windows() if z[0] == s); W, H = (r[2] - r[0]) / k, (r[3] - r[1]) / k; print("  window", W, H, "scale", k)
    for n in range(7): click(s, X + 80, T + 92 + n * 33.6); time.sleep(0.6); grey(s, f"m-{L}-{n}.png")
    click(s, X + 80, T + 92 + 33.6); time.sleep(0.6)
    for step in range(0, 5):
        grey(s, f"m-{L}-look{step}.png"); wheel(s, W / 2 + 80, H / 2, 2)
    before = grey(s, None); click(s, 893, 507); time.sleep(0.9); after = grey(s, f"m-{L}-mixer.png"); d = np.argwhere(abs(after - before) > 12); (y0, x0), (y1, x1) = d.min(0) / k, d.max(0) / k; print("  changed", x0, y0, x1, y1)
    check("the color mixer is inside the window", y1 < H - B and y0 > T, f"{y1 - T:.0f} of {H - B - T:.0f}")
    click(s, (x0 + x1) / 2 - 50, (y0 + y1) / 2 - 20); time.sleep(0.6); grey(s, f"m-{L}-mixed.png"); got = json.loads((DATA / "settings.json").read_text()).get("accent_color"); check("a color can be picked in it", got not in (None, "", "teal"), got)
    check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
