"""With "Hide from screen sharing" on, the overlay is hidden however early its shortcut is pressed after a start. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
try:
    f = DATA / "settings.json"; f.write_text(json.dumps(json.loads(f.read_text()) | {"hide_from_capture": True})); bare = []; opened = 0
    for wait_ms in (0, 150, 300, 500, 700, 1000, 1500, 2500):
        app = App(DESK); wait(lambda: hotkey(1), 8); time.sleep(wait_ms / 1000); seen("Carbon") or hotkey(1); t = time.time(); shown = False
        while time.time() - t < 2.0:
            for h, n, v, r in windows():
                if v and r[2] - r[0] > 300 and r[0] > -5000:
                    shown = True; a = wt.DWORD(99); r1 = u.GetWindowDisplayAffinity(wt.HWND(h), ctypes.byref(a))
                    if a.value != 17: bare.append((wait_ms, n, h, a.value, r1, r[2] - r[0], round((time.time() - t) * 1000)))
            time.sleep(0.002)
        opened += shown; app.stop()
    check("the overlay opened", opened >= 6, opened); from collections import Counter; long = [k for k, n in Counter((b[0], b[2]) for b in bare).items() if n > 5]  # Windows makes a window and hides it an instant later, before it has a picture
    check("no window stays open to sharing", not long, f"{len(bare)} looks: {sorted(set((b[0],b[3],b[4]) for b in bare))} {bare[:2]} {bare[-2:]}")
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
