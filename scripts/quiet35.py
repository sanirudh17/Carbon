"""Quick copies that were joined into one clip say so, and come apart again from the menu, also while they wait in the paste stack. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
def ctrl(h, vk):
    # The app reads Ctrl from its own keyboard state, so it is set there.
    t = u.GetWindowThreadProcessId(wt.HWND(h), None); me = k32.GetCurrentThreadId(); u.AttachThreadInput(me, t, True); s = (ctypes.c_ubyte * 256)(); u.GetKeyboardState(s); s[0x11] = s[0xA2] = 0x80; u.SetKeyboardState(s); key(h, vk); time.sleep(0.15); s[0x11] = s[0xA2] = 0; u.SetKeyboardState(s); u.AttachThreadInput(me, t, False)
MENU = DATA / "menu.json"
def now():
    for _ in range(50):
        try: return json.loads(MENU.read_text(encoding="utf-8"))
        except (OSError, ValueError): time.sleep(0.02)
    return {"rows": [], "sel": 0, "id": None}
def menu(h): MENU.unlink(missing_ok=True); ctrl(h, 0x4B); wait(MENU.exists, 3); time.sleep(0.3); return now()
def choose(h, action):
    m = menu(h); n = next((n for n, r in enumerate(m["rows"]) if r[1] == action), None)
    if n is None: return False
    for _ in range(n): key(h, 40); time.sleep(0.06)
    good = now()["sel"] == n; key(h, 13); time.sleep(0.6); return good
def shut(h):
    for _ in range(3):
        if seen("Carbon"): key(h, 27); time.sleep(0.4)
def open_(n=1): hotkey(n); h, _ = wait(lambda: seen("Carbon", 300 if n == 1 else 700)); time.sleep(0.8); return h
def copied(*ids): t = DATA / "test-copied.tmp"; t.write_text("\n".join(ids)); t.replace(DATA / "test-copied"); wait(lambda: not (DATA / "test-copied").exists(), 3); time.sleep(0.6)
A, B = "Then try it again: copy two different things quickly from the terminal", "If you like merging but not this often\nlower the time between copies"
def join(id, sec): sql("insert into entries(id,content_type,title,text_content,source_app,created_at,file_size,merged_lens) values(?,'text',?,?,'windowsterminal.exe',strftime('%Y-%m-%d %H:%M:%f','now','localtime',?),5,?)", id, A, f"{A}\n{B}", f"+{sec} seconds", f"{len(A)},{len(B)}")
top = lambda n: [r[0] for r in sql("select text_content from entries order by created_at desc limit ?", n)]
try:
    start({}); app.stop(); seed(20, 0); start({}); time.sleep(1.5); h = open_(); shut(h)
    join("two", 1); copied("two"); h = open_(); shot(h, "35-overlay.png"); m = menu(h); shot(h, "35-menu.png"); check("the menu offers to split it", ["Split into 2 clips", "Unmerge"] in m["rows"], m["rows"]); shut(h)
    h = open_(); check("into the paste stack", choose(h, "Queue")); shut(h)
    h = open_(); check("split", choose(h, "Unmerge")); shot(h, "35-split.png"); check("both copies are clips, the later on top", top(2) == [B, A], top(2))
    shut(h); h = open_(); ids = []
    for n in range(2): m = menu(h); ids.append(m["id"]); check(f"row {n}: in the stack, and no longer joined", any(r[0] == "Remove from paste stack" for r in m["rows"]) and not any(r[1] == "Unmerge" for r in m["rows"]), m["rows"]); key(h, 27); time.sleep(0.3); key(h, 40); time.sleep(0.2)
    check("the first copy is the clip there was", ids[1] == "two" and ids[0] != "two", ids); shut(h)
    join("lib", 5); copied("lib"); h = open_(2); shot(h, "35-library.png"); check("from the library too", choose(h, "Unmerge") and top(2) == [B, A] and not sql("select 1 from entries where merged_lens is not null"), top(2)); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
