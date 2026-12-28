"""Hidden from screen sharing right after a start, again and again: no window that can be seen may be without it, not even for a moment. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
def bare():
    'Windows on the screen that could be recorded.'
    out = []
    for h, t, v, r in windows():
        if t.startswith("Carbon"):
            a = wt.DWORD(); u.GetWindowDisplayAffinity(wt.HWND(h), ctypes.byref(a)); v = v and u.IsWindowVisible(wt.HWND(h))  # Windows says 0 for one that was just put away
            a.value != 17 and out.append((t, r[2] - r[0], "seen" if v and r[0] > -5000 else "put away"))
    return out
try:
    f = DATA / "settings.json"; f.write_text(json.dumps(json.loads(f.read_text()) | {"hide_from_capture": True})); start({}); app.stop(); seed(30, 2)
    for wait_s in (0, 0.3, 0.8, 1.5, 2.5, 0.1):
        app = App(DESK); wait(lambda: any(t == "Carbon" for _, t, _, _ in windows()), 8); time.sleep(wait_s); wait(lambda: hotkey(1), 5); bad, away, opened, end = [], [], False, time.time() + 2.2
        while time.time() < end:
            opened |= bool(seen("Carbon"))
            for b in bare(): (bad if b[2] == "seen" else away).append(b)
            time.sleep(0.004)
        late = bare(); hotkey(2); time.sleep(0.8); late2 = bare(); check(f"opened {wait_s} s after its start", opened and not bad and not [b for b in late + late2 if b[2] == "seen"], f"opened {opened}, recordable {len(bad)} looks {set(bad)}, put away without it {len(away)} looks {set(away)}, at the end {late} {late2}"); app.stop()
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
