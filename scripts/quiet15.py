"""An open dialog follows Glass and Solid as they are switched, like one opened afterwards. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
from PIL import ImageChops
X, T, B = 60, 32, 88
def far(a, b):
    d = np.asarray(ImageChops.difference(a.convert("RGB"), b.convert("RGB"))).max(axis=2); return int(np.percentile(d, 99)), round(float(d.mean()), 2)
import numpy as np
try:
    start({}); app.stop(); seed(30, 2); start({}); time.sleep(4.2)
    hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(1.2); r = next(z[3] for z in windows() if z[0] == h); k = scale(h); W, H = (r[2] - r[0]) / k, (r[3] - r[1]) / k
    click(h, 120, H - 114); s, _ = wait(lambda: seen("Carbon settings")); time.sleep(0.8); click(s, X + 80, T + 92 + 33.6); time.sleep(0.7)
    pick = {"solid": 734, "acrylic": 861}
    def mat(m): click(s, pick[m], 150); time.sleep(1.6)
    # Rename sits in the middle of the window, the menu in its lower right corner.
    kinds = {"rename": (lambda: key(h, 0x71), (W / 2 - 185, H / 2 - 75, W / 2 + 185, H / 2 + 60)), "menu": (lambda: click(h, W - X - 60, H - B - 24), (W - X - 225, H - B - 330, W - X - 10, H - B - 50))}
    for name, (open_, box) in kinds.items():
        cut = lambda tag: shot(h, f"n-switch-{name}-{tag}.png").crop([int(v * k) for v in box])
        def fresh(m): mat(m); open_(); time.sleep(1.0); i = cut("fresh-" + m); return i
        glass = fresh("acrylic"); mat("solid"); toSolid = cut("to-solid"); key(h, 27); time.sleep(0.5)
        solid = fresh("solid"); mat("acrylic"); toGlass = cut("to-glass"); key(h, 27); time.sleep(0.5)
        check(f"{name}: glass and solid differ", far(glass, solid)[1] > 0.5, far(glass, solid))
        check(f"{name}: open while going solid, it is solid", far(toSolid, solid)[1] < 0.5, far(toSolid, solid))
        check(f"{name}: open while going glass, it is glass", far(toGlass, glass)[1] < 0.5, far(toGlass, glass))
    check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
