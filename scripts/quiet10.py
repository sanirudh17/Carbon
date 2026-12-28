"""The interface size: the slider in Settings makes every real window larger, in the middle and on the screen. Needs solid: on glass the slider sits lower. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
def rect(h): return next(x[3] for x in windows() if x[0] == h)
def wide(h): r = rect(h); return (r[2] - r[0]) / scale(h)
try:
    start({}); app.stop(); seed(30, 2); start({}); time.sleep(2.0)
    hotkey(2); h, _ = wait(lambda: seen("Carbon")); time.sleep(1.0); hotkey(1); time.sleep(0.6); print("library", rect(h), wide(h))
    click(h, 120, 738); s, _ = wait(lambda: seen("Carbon settings")); check("settings open", s); time.sleep(0.6)
    click(s, 142, 160); time.sleep(0.5); shot(s, "z-before.png"); was = wide(s)
    click(s, 580, 462); time.sleep(1.2); shot(s, "z-after.png"); now = json.loads((DATA / "settings.json").read_text())["interface_size"]
    check("the size is kept", 105 <= now <= 145, now); check("settings grow with it", abs(wide(s) / was - now / 100) < 0.02, f"{was:.0f} to {wide(s):.0f}")
    k = scale(s); r = rect(s); z = now / 100; sw, sh = u.GetSystemMetrics(0), u.GetSystemMetrics(1); body = (r[0] + 60 * z * k, r[1] + 32 * z * k, r[2] - 60 * z * k, r[3] - 88 * z * k)
    check("and stay whole on the screen", body[0] >= 0 and body[1] >= 0 and body[2] <= sw and body[3] <= sh, [round(x) for x in body]); check("in the middle", abs((body[0] + body[2]) / 2 - sw / 2) < 4)
    key(s, 27); time.sleep(0.4); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
