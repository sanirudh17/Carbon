"""Pictures only: what the time goes to. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
def near(a, b): return all(abs(x - y) < 14 for x, y in zip(a, b))
def tint(n): return (40 + n * 24, 200 - n * 20, 90 + n * 10)
def look(h, x, y): k = scale(h); return shot(h).getpixel((int(x * k), int(y * k)))
def cost(h): t = time.time(); [shot(h) for _ in range(5)]; return (time.time() - t) * 200
try:
    start({}); app.stop(); seed(200, 8); start({}); t0 = time.time()
    while time.time() - t0 < 12 and len(list((DATA / "small").glob("*.png"))) < 14: time.sleep(0.05)
    print("copies on disk", len(list((DATA / "small").glob("*.png"))), f"{time.time()-t0:.1f} s after launch")
    for at, x, y in ((1, 620, 180), (2, 1000, 260)):
        hotkey(at); h, ms = wait(lambda: seen("Carbon")); print("window", at, f"{ms:.0f} ms, a look costs {cost(h):.0f} ms")
        for i in range(12): print("   ", f"{i*100} ms", look(h, x, y), end="") if i < 4 else None; time.sleep(0.1) 
        print()
        for n in range(1, 7): key(h, 40); _, ms = wait(lambda: near(look(h, x, y), tint(n)), 3); print(f"   down to {n}: {ms:.0f} ms, stall {stall(h, 0.15):.0f} ms")
        for n in range(5, 2, -1): key(h, 38); _, ms = wait(lambda: near(look(h, x, y), tint(n)), 3); print(f"   up to {n}: {ms:.0f} ms")
        key(h, 27); time.sleep(0.4)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
