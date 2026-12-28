"""Moves over pictures again and again, right after opening too, and wants each one there. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
def near(a, b): return all(abs(x - y) < 14 for x, y in zip(a, b))
def tint(n): return (40 + n * 24, 200 - n * 20, 90 + n * 10)
def seen_at(h, x, y): k = scale(h); return shot(h).getpixel((int(x * k), int(y * k)))
bad, looked, slow = [], 0, 0
try:
    start({}); app.stop(); seed()
    for run in range(int(os.environ.get("RUNS", "5"))):
        start({}); time.sleep(1.2); hotkey(1); wait(lambda: seen("Carbon")); wait(lambda: not seen("Carbon"), 1.5); time.sleep(0.2); seen("Carbon") or hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(0.3)
        for n in [0, 1, 2, 3, 4, 5, 4, 3, 2, 1, 2, 3, 4, 5]:
            if n: key(h, 40 if n > last else 38)
            last = n; got, ms = wait(lambda: near(seen_at(h, 620, 180), tint(n)), 2.5); looked += 1; slow = max(slow, ms if got else 0)
            if not got: at = seen_at(h, 620, 180); shot(h, f"p-{run}-{n}.png"); again, _ = wait(lambda: near(seen_at(h, 620, 180), tint(n)), 3); bad.append((run, n, at, "came later" if again else "never", bool(seen("Carbon")), [i for i in range(8) if near(at, tint(i))])); print(bad[-1], flush=True); break
        app.stop()
    check(f"every picture of {looked} came", not bad, (bad, f"slowest {slow:.0f} ms"))
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
