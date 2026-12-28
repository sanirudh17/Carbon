"""How every kind of text is shown: what the preview calls it, and that Markdown keeps its lines and loses no words. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
R_ = "=" * 50
TEXTS = [
    ("script", "text", f"{R_}\n1. INTRO & LOCAL MOCK NOTICE (0:00 - 0:30)\n{R_}\n\n[START ON: Browser at http://localhost:4200 — press F5 once]\n[HOVER MOUSE OVER: Yellow badge at top-right of the CENTER PANEL]\n\nHi everyone. Today I'll give a quick live demo.\n\n{R_}\n2. FEATURE SET HOME\n{R_}\n"),
    ("lines", "text", "**Name:** Ada\n**Role:** Engineer\nReplace <your-key> with **yours**\n\n- first point\n- second point\n\n1. open it\n2. close it\n\nLast line one\nLast line two"),
    ("banner", "text", f"{R_}\n1. INTRO & NOTICE\n{R_}\n\nRead **this** first.\nThen this.\n\n{R_}\n\n| Kind | Shown |\n|---|---|\n| code | with colors |\n\n```js\nconst x = 1;\n=====\n```\n"),
    ("page", "text", "# Readme\n\nThis program keeps everything that was copied, so that nothing is\never lost. It opens with a shortcut and shows the newest copies on\ntop, with the older ones under them, sorted by the day they were\nmade on.\n\n## Use\n\nPress the keys."),
    ("python", "code", "# load it\nimport os\n\n# and show it\nx = os.getcwd()\nprint(x)"),
    ("json", "code", "{\"a\": 1, \"text\": \"**bold** `x`\"}"),
]
try:
    start({}); app.stop(); seed(0, 0)
    for n, (id, kind, text) in enumerate(TEXTS): sql("insert into entries(id,content_type,title,text_content,source_app,created_at,file_size) values(?,?,'',?,'T3 Code.exe',strftime('%Y-%m-%d %H:%M:%f','now','localtime',?),?)", id, kind, text, f"-{n + 1} seconds", len(text))
    start({}); time.sleep(1.5); hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(0.8)
    for n, (id, kind, _) in enumerate(TEXTS):
        if n: key(h, 40); time.sleep(0.5)
        shot(h, f"37-{id}.png")
    check("still running", app.alive)
    got = dict(sql("select id, content_type from entries")); check("nothing was sorted anew", all(got[i] == k for i, k, _ in TEXTS), got)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
