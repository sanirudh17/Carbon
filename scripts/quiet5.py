"""What the overlay shows, moment by moment, the first time it opens and after. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
def at(i, x, y): k = scale(h); return i.getpixel((int(x * k), int(y * k)))
try:
    start({}); app.stop(); seed(2000, 8); start({}); time.sleep(2.0)
    small = sorted(p.name for p in (DATA / "small").glob("*")) if (DATA / "small").exists() else []; print("copies made before opening:", len(small), small[:4])
    for turn, idle in (("first", 0), ("second", 0), ("after 3 s idle", 3)):
        time.sleep(idle)
        t = time.time(); hotkey(1); h, _ = wait(lambda: seen("Carbon")); looks = []
        while time.time() - t < 1.0: a = time.time(); i = shot(h); looks.append((round((time.time() - t) * 1000), round((time.time() - a) * 1000), at(i, 620, 180)[:3], at(i, 150, 30)[:3]))
        print(turn); last = None
        for l in looks:
            if last is None or max(abs(a - b) for a, b in zip(l[2] + l[3], last[2] + last[3])) > 3: print("  ", l)
            last = l
        key(h, 27); wait(lambda: not seen("Carbon")); time.sleep(0.6)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
