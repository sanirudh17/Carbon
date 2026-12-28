"""How smoothly Settings opens: runs the app on the hidden desktop with Rune's own frame log."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
import re
def pictures(h, sec):
    'Every different picture the window shows, taken as fast as they come, and when.'
    out, last, t = [], None, time.time()
    while time.time() - t < sec:
        i = shot(h).resize((120, 80)).tobytes()
        if i != last: out.append(round((time.time() - t) * 1000)); last = i
    return out
try:
    start({}); app.stop(); seed(60, 4); start({}); time.sleep(3.5)
    hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(1.2); rr = next(z[3] for z in windows() if z[0] == h); HH = (rr[3] - rr[1]) / scale(h)
    import psutil; P = psutil.Process(app.pi.pid); cpu = lambda: sum(P.cpu_times()[:2]) * 1000
    c = cpu(); time.sleep(1.0); print(f"idle: {cpu() - c:.0f} ms cpu in 1 s")
    for n in range(4):
        c = cpu(); click(h, 120, HH - 114); s, ms = wait(lambda: seen("Carbon settings")); time.sleep(0.25); a = cpu(); time.sleep(0.6); b = cpu(); print(f"open {n}: window {ms:.0f} ms, cpu {a - c:.0f} ms in the first 250, {b - a:.0f} after", flush=True); key(s, 27); time.sleep(0.5)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
