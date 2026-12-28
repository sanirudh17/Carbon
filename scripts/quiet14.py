"""Settings for a type's own time and screen sharing, and the button of an empty snippet list. See quiet.py. LOOK names the pictures."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
import numpy as np
L = os.environ.get("LOOK", "dark"); X, T, B = 60, 32, 88
try:
    start({}); app.stop(); seed(60, 3); sql("delete from snippets"); start({}); time.sleep(1.2)
    hotkey(1); wait(lambda: seen("Carbon")); wait(lambda: not seen("Carbon"), 5); time.sleep(0.4); seen("Carbon") or hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(0.8)
    sql("delete from snippets"); key(h, 46); time.sleep(0.5); click(h, X + 99, T + 475 - 25); time.sleep(1.0); i = shot(h, f"n-{L}-nosnips.png"); key(h, 27); time.sleep(0.4)
    # The button's rim, and its words between: as much above the capital letters as under them.
    k = scale(h) if u.IsWindow(wt.HWND(h)) else 1.25; a = np.asarray(i.convert("L")).astype(int); x0 = int((X + 8) * k); part = a[int((T + 48) * k):int((T + 300) * k), x0:x0 + int(200 * k)]
    np.save("target/live/button.npy", part)
    hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(1.2); r = next(z[3] for z in windows() if z[0] == h); H = (r[3] - r[1]) / scale(h)
    click(h, 120, H - 114); s, _ = wait(lambda: seen("Carbon settings")); check("settings open", s); time.sleep(0.8)
    for n in range(7): click(s, X + 80, T + 92 + n * 33.6); time.sleep(0.7); shot(s, f"n-{L}-set{n}.png")
    check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
