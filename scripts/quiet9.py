"""How fast the windows open from the very first press, what impatient presses do, and that a drop on another app leaves
Carbon alive. All on a hidden desktop: see quiet.py. `CARBON_QUIET` keeps the drop from reaching the clipboard."""
import os, threading; os.environ["CARBON_QUIET"] = os.environ["CARBON_DIAG_LOG"] = "1"
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
u.CreateWindowExW.restype = wt.HWND; u.CreateWindowExW.argtypes = [wt.DWORD, wt.LPCWSTR, wt.LPCWSTR, wt.DWORD] + [ctypes.c_int] * 4 + [wt.HWND, wt.HMENU, wt.HINSTANCE, ctypes.c_void_p]
other = []
def neighbour():
    'Another app, over the whole screen but never in front: it takes no drops.'
    u.SetThreadDesktop(desk); other.append(u.CreateWindowExW(0x08000008, "Edit", "neighbour", 0x90000000, 0, 0, 4000, 3000, None, None, None, None)); m = wt.MSG()
    while u.GetMessageW(ctypes.byref(m), None, 0, 0) > 0: u.DispatchMessageW(ctypes.byref(m))
def answers(h, ms=1500): x = ctypes.c_size_t(); return bool(u.SendMessageTimeoutW(h, 0, 0, 0, 2, ms, ctypes.byref(x)))
def cloaked(h): v = wt.DWORD(); ctypes.windll.dwmapi.DwmGetWindowAttribute(wt.HWND(h), 14, ctypes.byref(v), 4); return v.value & 1
def on_screen(): h = seen("Carbon"); r = next((x[3] for x in windows() if x[0] == h), None); return h if h and r[0] > -5000 and not cloaked(h) else None
def drawn(h): i = shot(h); k = scale(h); return max(sum(i.getpixel((int(x * k), int(180 * k)))) for x in (120, 400)) > 40
def opening(n, name, limit):
    t = time.time(); hotkey(n); h, _ = wait(on_screen); ms = (time.time() - t) * 1000; check(name, h and ms < limit and wait(lambda: drawn(h), 2)[0], f"{ms:.0f} ms from the press to the uncloaked window"); return h
ONLY = os.environ.get("ONLY")
try:
    start({}); app.stop(); seed(300, 6); start({}); time.sleep(float(os.environ.get("REST", 3)))
    if not ONLY:
     check("nothing shows after starting", not on_screen())
     h = opening(1, "overlay, first press ever", 250); time.sleep(1.2); check("  and it stays open", on_screen()); key(h, 27); time.sleep(0.5)
     for n in range(3): h = opening(1, f"  press {n + 2}", 250); time.sleep(0.4); key(h, 27); time.sleep(0.4)
     hotkey(1); time.sleep(0.03); hotkey(1); time.sleep(0.03); hotkey(1); time.sleep(0.8); check("impatient presses leave it open", on_screen()); hotkey(1); time.sleep(0.5); check("a later press closes it", not on_screen())
     l = opening(2, "library, first press ever", 400); time.sleep(0.5); hotkey(2); time.sleep(0.5); check("its shortcut closes it", not on_screen()); opening(2, "  again", 250); time.sleep(0.4); hotkey(2); time.sleep(0.5)
    threading.Thread(target=neighbour, daemon=True).start(); wait(lambda: other, 2)
    for turn in range(3):
        hotkey(1); h, _ = wait(on_screen); time.sleep(0.6)
        if not h: check(f"opens for drop {turn + 1}", False); break
        p = lambda x, y: point(h, x, y); u.PostMessageW(h, 0x200, 0, p(130, 379)); time.sleep(0.05); u.PostMessageW(h, 0x201, 1, p(130, 379)); time.sleep(0.03)
        for i in range(1, 9): u.PostMessageW(h, 0x200, 1, p(130 + i * 6, 379 + i * 3)); time.sleep(0.015)
        nudge = lambda: (u.PostMessageW(h, 0x200, 0, p(200, 420)), time.sleep(0.04), not on_screen())[-1]; gone, ms = wait(nudge, 5); time.sleep(0.4); check(f"drop {turn + 1} puts the overlay away", gone, f"{ms:.0f} ms"); good = answers(h); check("  and Carbon still answers", good)
        if not good: break
    check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
