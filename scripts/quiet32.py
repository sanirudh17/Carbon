"""In the library's History the chosen clip stays chosen when a newer one arrives above it: Ctrl+D (favorite) says which clip it is. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
def ctrl(h, vk):
    # The app reads Ctrl from its own keyboard state, so it is set there.
    t = u.GetWindowThreadProcessId(wt.HWND(h), None); me = k32.GetCurrentThreadId(); u.AttachThreadInput(me, t, True); s = (ctypes.c_ubyte * 256)(); u.GetKeyboardState(s); s[0x11] = s[0xA2] = 0x80; u.SetKeyboardState(s); key(h, vk); time.sleep(0.15); s[0x11] = s[0xA2] = 0; u.SetKeyboardState(s); u.AttachThreadInput(me, t, False)
stars = lambda: {r[0] for r in sql("select id from entries where is_pinned=1")}
def star(h):
    'Presses Ctrl+D and says whose star changed.'
    was = stars(); ctrl(h, 0x44); wait(lambda: stars() != was, 3); time.sleep(0.5); return sorted(was ^ stars())
try:
    start({}); app.stop(); seed(60, 0); start({}); time.sleep(1.5); hotkey(2); h, _ = wait(lambda: seen("Carbon", 700)); check("the library opens", h); time.sleep(1)
    click(h, 480, 420); time.sleep(0.6); shot(h, '_32.png')
    a = star(h); check("a clip is chosen", len(a) == 1, a)
    sql("insert into entries(id,content_type,title,text_content,source_app,created_at,file_size) values('newer','text','Newer','Newer','x.exe',datetime('now','localtime','+5 seconds'),5)")
    b = star(h); check("the same clip answers", b == a, b)  # its reload finds the new clip above
    c = star(h); check("it is still the chosen one once a newer clip is above it", c == a, f"chosen {a}, then {c}"); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
