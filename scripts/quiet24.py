"""Clip reminders: set, ring while running, missed while off, several at once, what is pressed. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
os.environ["CARBON_QUIET"] = "1"
import re; from datetime import datetime, timedelta
L = os.environ.get("LOOK", "dark"); X, T = 60, 32
def write(h, words):
    for ch in words: u.PostMessageW(h, 0x102, ord(ch), 0); time.sleep(0.015)
    time.sleep(0.4)
def ctrl(h, vk):
    # The app reads Ctrl from its own keyboard state, so it is set there.
    t = u.GetWindowThreadProcessId(wt.HWND(h), None); me = k32.GetCurrentThreadId(); u.AttachThreadInput(me, t, True); s = (ctypes.c_ubyte * 256)(); u.GetKeyboardState(s); s[0x11] = s[0xA2] = 0x80; u.SetKeyboardState(s); key(h, vk); time.sleep(0.15); s[0x11] = s[0xA2] = 0; u.SetKeyboardState(s); u.AttachThreadInput(me, t, False)
def overlay():
    'The very first one on a desktop nobody is at puts itself away again, as nothing there keeps the keyboard.'
    hotkey(1); wait(lambda: seen("Carbon")); wait(lambda: not seen("Carbon"), 4); time.sleep(0.3); seen("Carbon") or hotkey(1); return wait(lambda: seen("Carbon"))[0]
tall = lambda: next((z[0] for z in windows() if z[1] == "Carbon" and z[2] and z[3][3] - z[3][1] > 900 and z[3][0] > -5000), None)
FMT = "%Y-%m-%d %H:%M:%S"
def at(id): r = sql("select remind_at, remind_rang from entries where id=?", id)[0]; return (r[0] and datetime.strptime(r[0], FMT), r[1])
def ago(id, mins): sql("update entries set remind_at=?, remind_rang=0 where id=?", (datetime.now() - timedelta(minutes=mins)).strftime(FMT), id)
def toasts(): f = DATA / "toasts.txt"; return f.read_text(encoding="utf-8").splitlines() if f.exists() else []
def press(tag, what): (DATA / "press.new").write_text(f"{tag}\t{what}", encoding="utf-8"); (DATA / "press.new").rename(DATA / "press.txt")
def fresh(): app.stop(); (DATA / "toasts.txt").unlink(missing_ok=True)
try:
    start({}); app.stop(); seed(20, 2)
    start({}); time.sleep(1); h = overlay(); x, ms = wait(lambda: max(shot(h).resize((40, 30)).convert("L").getdata()) > 60, 8); check("the overlay is drawn", x, round(ms)); time.sleep(0.8); key(h, 40); time.sleep(0.2); ctrl(h, 0x54); time.sleep(0.8); shot(h, f"rm-{L}-page.png")
    key(h, 38); time.sleep(0.3); key(h, 13); time.sleep(0.8); write(h, "in 1 min"); shot(h, f"rm-{L}-pick.png"); t0 = time.time(); key(h, 13); time.sleep(0.9); shot(h, f"rm-{L}-set.png")
    mine = sql("select id, remind_at from entries where remind_at is not null"); check("a typed time is kept", len(mine) == 1 and 20 < (datetime.strptime(mine[0][1], FMT) - datetime.now()).total_seconds() < 62, mine)
    id = mine[0][0]; check("nothing rings before its time", not toasts())
    x, _ = wait(toasts, 75); late = (datetime.now() - at(id)[0]).total_seconds(); check("it rings on time while Carbon runs", x and "Due now" in x[0] and 0 <= late < 3 and at(id)[1] == 1, (round(late, 1), x and x[0][:90]))
    time.sleep(0.6); shot(h, f"rm-{L}-due.png"); press(id, f"hour:{id}"); wait(lambda: at(id)[1] == 0); a = at(id); check("In an hour puts it off", a[1] == 0 and 55 < (a[0] - datetime.now()).total_seconds() / 60 <= 60.1, a)
    fresh(); ago("t3", 52); start({}); x, _ = wait(toasts); check("missed while off, it comes at the start", x and len(x) == 1 and "Was due at" in x[0], x and x[0][:260])
    press("t3", "open:t3"); b, _ = wait(tall, 8); time.sleep(1.2); b and shot(b, f"rm-{L}-opened.png"); check("Open shows the clip and ends the reminder", b and at("t3")[0] is None, at("t3"))
    fresh(); start({}); time.sleep(2); check("what was dealt with stays quiet", not toasts(), toasts())
    fresh(); [ago(i, m) for i, m in (("t3", 90), ("t5", 45), ("t8", 10), ("p1", 1500))]; start({}); x, _ = wait(toasts); time.sleep(0.5); x = toasts(); check("several come as one", len(x) == 1 and "4 reminders while you were away" in x[0], x and x[0][:300])
    press("list", "list"); b, _ = wait(tall, 8); time.sleep(1.2); b and shot(b, f"rm-{L}-list.png"); check("which opens the list", b)
    fresh(); start({}); time.sleep(2); check("nobody is told twice, and the marks stay", not toasts() and at("t5")[1] == 1, (toasts(), at("t5")))
    press("t9", "x"); (DATA / "press.txt").unlink(missing_ok=True); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
