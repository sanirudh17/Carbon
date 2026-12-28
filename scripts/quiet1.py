"""First quiet test: how long opening windows and pictures takes with 2,000 clips. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
def near(a, b): return all(abs(x - y) < 14 for x, y in zip(a, b))
def tint(n): return (40 + n * 24, 200 - n * 20, 90 + n * 10)
def seen_at(h, x, y): k = scale(h); return shot(h).getpixel((int(x * k), int(y * k)))
try:
    start({}); check("starts", app.alive); app.stop(); seed(); start({}); time.sleep(2.0)
    check("finds its shortcut window", hotkey(1)); h, ms = wait(lambda: seen("Carbon")); check("overlay opens", h and ms < 150, f"{ms:.0f} ms")
    _, ms = wait(lambda: near(seen_at(h, 620, 180), tint(0)), 4); check("its first picture is there", ms < 300, f"{ms:.0f} ms after opening"); shot(h, "q-overlay.png")
    # Nothing on a hidden desktop has the keyboard, so the first overlay puts itself away after 600 ms, as when another app was chosen.
    wait(lambda: not seen("Carbon"), 1.5); time.sleep(0.2); seen("Carbon") or hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(0.3)
    for n in range(1, 6): key(h, 40); _, ms = wait(lambda: near(seen_at(h, 620, 180), tint(n)), 4); check(f"  picture {n + 1}", ms < 250, f"{ms:.0f} ms, one look costs about 25")
    key(h, 27); gone, ms = wait(lambda: not seen("Carbon")); check("Escape puts it away", gone, f"{ms:.0f} ms")
    hotkey(2); h, ms = wait(lambda: seen("Carbon")); check("library opens", h and ms < 600, f"{ms:.0f} ms"); s = stall(h, 1.0); check("  and keeps answering", s < 250, f"longest wait {s:.0f} ms"); shot(h, "q-library.png")
    w = {x[0] for x in windows()}; r = next(x[3] for x in windows() if x[0] == h); H = (r[3] - r[1]) / scale(h)
    for n in range(1, 6): key(h, 40); _, ms = wait(lambda: near(seen_at(h, 1000, 260), tint(n)), 4); check(f"  picture {n + 1}", ms < 250, f"{ms:.0f} ms")
    click(h, 60 + 60, H - 88 - 26); s, ms = wait(lambda: seen("Carbon settings")); check("settings open", s and ms < 700, f"{ms:.0f} ms")
    if s: q = stall(s, 1.0); check("  and keep answering", q < 250, f"longest wait {q:.0f} ms"); shot(s, "q-settings.png")
    if s: click(s, 60 + 880 - 24, 32 + 24); time.sleep(0.4); check("settings close", not seen("Carbon settings")); click(h, 60 + 60, H - 88 - 26); s, ms = wait(lambda: seen("Carbon settings")); check("settings open again", s and ms < 200, f"{ms:.0f} ms")
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
print("ALL PASS" if ok else "SOME FAILED")
