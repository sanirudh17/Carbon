"""The error in a log, a list split into the stack, the page a clip is from, work sessions, and an agent reading clips. LOOK=dark|light. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
import subprocess
L = os.environ.get("LOOK", "dark"); X, T = 60, 32
LOG = "".join(f"   Compiling thing-{n} v0.1.{n}\n" for n in range(20)) + "error[E0308]: mismatched types\n  --> src/live.rs:512:31\n   |\n512 |     self.stack = queue::list();\n   |                  ^^^^^^^^^^^^^ expected `Vec<Clip>`\n\nerror: could not compile `carbon` due to 1 previous error\n"
def put(id, text, secs, app="chrome.exe", page=None): sql("insert into entries(id,content_type,title,text_content,source_app,created_at,file_size,source_url) values(?,'text',?,?,?,datetime('now','localtime',?),?,?)", id, text.strip().split("\n")[0], text, app, f"+{secs} second", len(text), page)
def write(h, words):
    for ch in words: u.PostMessageW(h, 0x102, ord(ch), 0); time.sleep(0.015)
    time.sleep(0.4)
def ctrl(h, vk):
    # The app reads Ctrl from its own keyboard state, so it is set there.
    t = u.GetWindowThreadProcessId(wt.HWND(h), None); me = k32.GetCurrentThreadId(); u.AttachThreadInput(me, t, True); s = (ctypes.c_ubyte * 256)(); u.GetKeyboardState(s); s[0x11] = s[0xA2] = 0x80; u.SetKeyboardState(s); key(h, vk); time.sleep(0.15); s[0x11] = s[0xA2] = 0; u.SetKeyboardState(s); u.AttachThreadInput(me, t, False)
def ask(*calls):
    lines = [{"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "Quiet test"}}}, {"jsonrpc": "2.0", "method": "notifications/initialized"}] + [{"jsonrpc": "2.0", "id": n + 1, "method": "tools/call", "params": {"name": c, "arguments": a}} for n, (c, a) in enumerate(calls)]
    p = subprocess.run([str(EXE), "--mcp"], input="".join(json.dumps(l) + "\n" for l in lines), capture_output=True, text=True, encoding="utf-8", timeout=20, env=os.environ | {"CARBON_DATA": str(DATA)}, creationflags=0x08000000)
    return [json.loads(l)["result"] for l in p.stdout.splitlines()][1:]
try:
    start({}); app.stop(); seed(40, 2); put("list", "- a warmer headline\n- one big picture\n- fewer words", 1, page="https://www.x.com/ideas/1"); put("log", LOG, 2, "windowsterminal.exe", "https://github.com/anomalyco/rune/actions/runs/91"); sql("insert into clip_pastes(clip_id,app,at) values('log','slack.exe',datetime('now','localtime'))")
    start({}); time.sleep(1.2); hotkey(1); wait(lambda: seen("Carbon")); wait(lambda: not seen("Carbon"), 5); time.sleep(0.4); seen("Carbon") or hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(0.9); shot(h, f"w-{L}-log.png")
    ctrl(h, 0x4B); time.sleep(0.7); shot(h, f"w-{L}-log-menu.png"); key(h, 40); time.sleep(0.2); key(h, 13); time.sleep(0.6); shot(h, f"w-{L}-ways.png"); key(h, 37); time.sleep(0.4); [key(h, 38) for _ in range(3)]; time.sleep(0.2); key(h, 39); time.sleep(0.6); shot(h, f"w-{L}-more.png"); key(h, 27); time.sleep(0.3); key(h, 27); time.sleep(0.4)
    key(h, 40); time.sleep(0.4); shot(h, f"w-{L}-list.png"); ctrl(h, 0x4B); time.sleep(0.6); key(h, 40); time.sleep(0.2); key(h, 39); time.sleep(0.6); shot(h, f"w-{L}-list-menu.png"); key(h, 13); time.sleep(0.9); shot(h, f"w-{L}-split.png"); key(h, 27); time.sleep(0.5)
    hotkey(2); tall = lambda: next((z[0] for z in windows() if z[1] == "Carbon" and z[2] and z[3][3] - z[3][1] > 900 and z[3][0] > -5000), None); b, _ = wait(tall, 4)
    if not b: hotkey(2); b, _ = wait(tall, 4)
    time.sleep(1.0); shot(b, f"w-{L}-library.png")
    if os.environ.get("LOOKONLY"): sys.exit()
    click(b, *json.loads(os.environ.get("AT", "[0,0]"))); time.sleep(0.8); shot(b, f"w-{L}-begin.png"); write(b, "Landing page"); key(b, 13); time.sleep(0.9); shot(b, f"w-{L}-on.png")
    check("a session is on", sql("select name from collections where recording=1") == [("Landing page",)], sql("select name,session,recording from collections"))
    off = ask(("search_clips", {})); check("an agent gets nothing while the setting is off", off[0]["isError"] and "turned off" in off[0]["content"][0]["text"], off)
    app.stop(); f = DATA / "settings.json"; f.write_text(json.dumps(json.loads(f.read_text()) | {"agents_read": True, "paste_by_app": {"windowsterminal.exe": "path", "slack.exe": "plain"}}))
    start({}); time.sleep(1); got = ask(("search_clips", {"query": "headline"}), ("read_clip", {"id": "log"}), ("latest_screenshot", {})); check("with it on an agent finds, reads and sees, while Carbon runs", '"list"' in got[0]["content"][0]["text"] and "E0308" in got[1]["content"][0]["text"] and got[2]["content"][0]["type"] == "image", [str(g)[:90] for g in got])
    hotkey(2); b, _ = wait(tall, 4)
    if not b: hotkey(2); b, _ = wait(tall, 4)
    time.sleep(1.0); r = next(z[3] for z in windows() if z[0] == b); k = scale(b); shot(b, f"w-{L}-again.png"); click(b, 120, (r[3] - r[1]) / k - 114); s, _ = wait(lambda: seen("Carbon settings")); time.sleep(1.0); shot(s, f"w-{L}-set.png")
    for n, name in enumerate(["look", "keys", "acts", "rules", "private"]): pass
    r = next(z[3] for z in windows() if z[0] == s); W, H = (r[2] - r[0]) / k, (r[3] - r[1]) / k; p = int(r[1] + H / 2 * k) << 16 | int(r[0] + W / 2 * k)
    for name, y in json.loads(os.environ.get("PAGES", "[]")):
        click(s, X + 80, y); time.sleep(0.7); shot(s, f"w-{L}-{name}.png"); u.PostMessageW(s, 0x200, 0, point(s, W / 2 + 80, H / 2))
        for _ in range(16): u.PostMessageW(s, 0x20A, (-120 & 0xffff) << 16, p); time.sleep(0.03)
        time.sleep(0.9); shot(s, f"w-{L}-{name}-end.png")
    check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
