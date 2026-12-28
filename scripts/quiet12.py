"""Glass to Solid and back, and the Blur slider: what the window draws on the way."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))

import numpy as np
def watch(s, sec):
    k = scale(s); out = []; t = time.time()
    while time.time() - t < sec: i = shot(s); out.append((round((time.time() - t) * 1000), i.getpixel((int(700 * k), int(56 * k)))[1], i.getpixel((int(160 * k), int(560 * k)))[1]))
    return out
def saved(): return json.loads((DATA / "settings.json").read_text(encoding="utf-8"))
try:
    start({}); time.sleep(2.5); hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(1); rr = next(z[3] for z in windows() if z[0] == h); HH = (rr[3] - rr[1]) / scale(h)
    click(h, 120, HH - 114); s, _ = wait(lambda: seen("Carbon settings")); time.sleep(1); click(s, 140, 160); time.sleep(0.8)
    for name, x, want in (("solid", 733, "solid"), ("glass", 861, "acrylic"), ("solid", 733, "solid"), ("glass", 861, "acrylic")):
        click(s, x, 150); w = watch(s, 0.9); time.sleep(0.3); check(f"to {name}", saved()["window_material"] == want and max(a[1] for a in w) < 45 and min(a[1] for a in w) > 3, f"{len(w)} looks, window {[a[1] for a in w]}")
    k = scale(s); at = lambda i, x: i.getpixel((int(x * k), int(330 * k)))
    def lines():
        'How clearly the lines behind the glass of the preview show.'
        a = np.asarray(shot(s).convert('L').crop([int(v * k) for v in (735, 320, 845, 398)])).astype(float); return round(float(np.abs(np.diff(a, axis=0)).mean()), 3)
    def drag(y, x0, x1, look=None):
        'The picture after every step while the button is still down, then what is saved once it is let go.'
        p = lambda x: point(s, x, y); u.PostMessageW(s, 0x200, 0, p(x0)); u.PostMessageW(s, 0x201, 1, p(x0)); out = []
        for n in range(1, 7): u.PostMessageW(s, 0x200, 1, p(x0 + (x1 - x0) * n / 6)); time.sleep(0.12); out.append(look() if look else (at(shot(s), 385), at(shot(s), 512)))
        u.PostMessageW(s, 0x202, 0, p(x1)); time.sleep(0.4); return out
    a = drag(520, 850, 424, lines); check("Blur down, live", saved()["glass_blur"] <= 3 and len(set(a)) >= 4 and a == sorted(a) and a[-1] > a[0] + 0.3, (saved()["glass_blur"], a)); shot(s, "m-low.png")
    a = drag(520, 424, 852, lines); check("Blur up, live", saved()["glass_blur"] >= 97 and len(set(a)) >= 4 and a == sorted(a, reverse=True) and a[0] > a[-1] + 0.3, (saved()["glass_blur"], a)); shot(s, "m-after.png")
    a = drag(484, 637, 852); check("Clear up, live", saved()["glass_strength"] >= 97 and len(set(a)) >= 4, (saved()["glass_strength"], a)); shot(s, "m-clear.png")
    a = drag(484, 852, 424); check("Clear down, live", saved()["glass_strength"] <= 3 and len(set(a)) >= 4, (saved()["glass_strength"], a)); shot(s, "m-dense.png")
    check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
