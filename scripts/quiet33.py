"""Clips that arrive one at a time (Event::Clip) land where reading the whole history would put them. Ctrl+D (favorite) says which clip a row is.
The clipboard is not touched: the debug build reads the file "test-copied" instead. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
def ctrl(h, vk):
    # The app reads Ctrl from its own keyboard state, so it is set there.
    t = u.GetWindowThreadProcessId(wt.HWND(h), None); me = k32.GetCurrentThreadId(); u.AttachThreadInput(me, t, True); s = (ctypes.c_ubyte * 256)(); u.GetKeyboardState(s); s[0x11] = s[0xA2] = 0x80; u.SetKeyboardState(s); key(h, vk); time.sleep(0.15); s[0x11] = s[0xA2] = 0; u.SetKeyboardState(s); u.AttachThreadInput(me, t, False)
stars = lambda: {r[0] for r in sql("select id from entries where is_pinned=1")}
def star(h):
    was = stars(); ctrl(h, 0x44); wait(lambda: stars() != was, 3); time.sleep(0.4); return "".join(sorted(was ^ stars()))
def new(id, sec): sql("insert into entries(id,content_type,title,text_content,source_app,created_at,file_size) values(?,'text',?,?,'x.exe',strftime('%Y-%m-%d %H:%M:%f','now','localtime',?),5)", id, id, id, f"+{sec} seconds")
def copied(*ids): t = DATA / "test-copied.tmp"; t.write_text("\n".join(ids)); t.replace(DATA / "test-copied"); wait(lambda: not (DATA / "test-copied").exists(), 3); time.sleep(0.6)
def row(n):
    'Which clip row n of the overlay is. Opens it anew, as starring reads everything again.'
    hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(0.6)
    for _ in range(n): key(h, 40); time.sleep(0.1)
    x = star(h); key(h, 27); wait(lambda: not seen("Carbon"), 3); time.sleep(0.3); return x
try:
    start({}); app.stop(); seed(60, 0); start({}); time.sleep(1.5); hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(0.6); key(h, 27); wait(lambda: not seen("Carbon"), 3)
    new("a", 1); copied("a"); x = row(0); check("a new clip is on top", x == "a", x)
    new("b", 2); new("c", 3); copied("b", "c"); x = row(1); check("of two quick copies the first is there too", x == "b", f"second row: {x}")
    sql("update entries set created_at=strftime('%Y-%m-%d %H:%M:%f','now','localtime','+4 seconds') where id='t20'"); copied("t20"); x = row(0); check("one copied before comes back to the top", x == "t20", x)
    sql("update entries set created_at=strftime('%Y-%m-%d %H:%M:%f','now','localtime','+5 seconds') where id='t30'"); new("d", 6); copied("t30", "d"); x = row(1); check("also when another follows at once", x == "t30", f"second row: {x}")
    hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(0.6)
    for _ in range(5): key(h, 40); time.sleep(0.1)
    want = sql("select id from entries order by created_at desc limit 1 offset 5")[0][0]; new("e", 7); copied("e"); x = star(h); check("the overlay's chosen clip stays chosen", x == want, f"{want}, {x}"); key(h, 27); wait(lambda: not seen("Carbon"), 3); time.sleep(0.4)
    hotkey(2); h, _ = wait(lambda: seen("Carbon", 700)); time.sleep(1); click(h, 480, 420); time.sleep(0.5); x = star(h); new("f", 8); copied("f"); y = star(h); check("the library's too", x and x == y, f"{x}, {y}"); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
