"""How much the sidebar stands out: pictures at 0, 50 and 100%, and the slider itself dragged on the Appearance page. LOOK=dark|light, MAT=solid|acrylic. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
import numpy as np
L, M = os.environ.get("LOOK", "dark"), os.environ.get("MAT", "solid"); X, T = 60, 32; base = json.loads(os.environ.get("CARBON_SET", "{}")); diff = []
def look(v):
    f = DATA / "settings.json"; f.write_text(json.dumps(json.loads(f.read_text()) | base | {"theme": L, "window_material": M, "sidebar_strength": v})); start({})
    got = json.loads(f.read_text()); assert (got["theme"], got["window_material"], got["sidebar_strength"]) == (L, M, v), got
try:
    look(50); app.stop(); seed(12, 1)
    for v in (0, 50, 100):
        look(v); time.sleep(1.2); hotkey(1); wait(lambda: seen("Carbon")); wait(lambda: not seen("Carbon"), 5); time.sleep(0.4)
        hotkey(2); tall = lambda: next((z[0] for z in windows() if z[1] == "Carbon" and z[2] and z[3][3] - z[3][1] > 900 and z[3][0] > -5000), None); h, _ = wait(tall, 4)
        if not h: hotkey(2); h, _ = wait(tall, 4)
        time.sleep(1.0); i = shot(h, f"side-{L}-{M}-{v}.png"); k = scale(h); a = np.asarray(i.convert("L")).astype(int)
        y = int((T + 640) * k); side, pane = a[y, int((X + 30) * k)], a[y, int((X + 242) * k)]; diff.append(abs(int(side) - int(pane))); print("  ", v, "sidebar", side, "window", pane)
        if v < 100: app.stop()
    check("the sidebar stands out more and more", diff[0] <= 1 and diff[2] >= diff[1] + 4, diff)
    r = next(z[3] for z in windows() if z[0] == h); click(h, 120, (r[3] - r[1]) / k - 114); s, _ = wait(lambda: seen("Carbon settings")); time.sleep(0.8); click(s, X + 80, T + 92 + 33.6); time.sleep(0.7)
    r = next(z[3] for z in windows() if z[0] == s); W, H = (r[2] - r[0]) / k, (r[3] - r[1]) / k; p = (int(r.top + H / 2 * k) if hasattr(r, "top") else int(r[1] + H / 2 * k)) << 16 | int(r[0] + W / 2 * k)
    u.PostMessageW(s, 0x200, 0, point(s, W / 2 + 80, H / 2))
    for _ in range(14): u.PostMessageW(s, 0x20A, (-120 & 0xffff) << 16, p); time.sleep(0.03)
    time.sleep(0.9); shot(s, f"side-{L}-{M}-page.png"); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
