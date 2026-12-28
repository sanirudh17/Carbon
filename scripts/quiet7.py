"""Formatted copies in the library, from a copy of a data folder (FROM=folder, read only). Pictures: target/live/rich-*.png"""
import os, pathlib, sqlite3
src = (pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8"); exec(src.replace("Path(__file__)", "Path(%r)" % str(pathlib.Path(__file__))))
a = sqlite3.connect(f"file:{pathlib.Path(os.environ['FROM']) / 'carbon_history.db'}?mode=ro", uri=True); b = sqlite3.connect(DATA / "carbon_history.db"); a.backup(b); b.close()
c = sqlite3.connect(DATA / "carbon_history.db"); c.execute("update entries set created_at=datetime('now','localtime','+1 minute') where content_type='rich_text' and html_content like '%<img%'")
DOC = '''<h2>Release notes</h2><p>Carbon <b>0.2</b> is <i>nearly</i> <s>done</s> ready, see <a href="https://example.com/notes">the notes</a> or run <code>carbon --help</code>. Some words are <span style="background-color:#ffe278">marked</span> and some are <span style="color:#777">grey</span>.</p>
<ul><li>Copies keep their look<ul><li>and nested points</li></ul></li><li>Pictures load</li></ul><ol start=3><li>Third</li><li>Fourth</li></ol><blockquote><p>A line somebody else said.</p></blockquote>
<table><tr><th>Name</th><th>Kind</th><th>Size</th></tr><tr><td>notes.md</td><td>Text</td><td>4 KB</td></tr><tr><td>photo.png</td><td bgcolor="#dff5e3">Picture</td><td>1.2 MB</td></tr></table><pre>fn main() {\n    println!("hi");\n}</pre><hr><p><img src="https://example.invalid/x.png" alt="A picture that can’t be had" width=300 height=120></p>'''
import re
for n, (ground, html) in enumerate([("", DOC), ("light", f'<div style="background-color:#fff;color:#222">{DOC}</div>')]):
    c.execute("insert into entries(id,content_type,title,text_content,html_content,source_app,created_at,file_size) values(?,?,?,?,?,?,datetime('now','localtime',?),?)", (f"doc{n}", "rich_text", "Release notes", re.sub("<[^>]+>", " ", DOC), html, "msedge.exe", f"-{n} minutes", 900))
c.commit(); c.close()
was = dict(a.execute("select id,content_type from entries")); a.close()
try:
    start({}); hotkey(int(os.environ.get("N", 2))); h, ms = wait(lambda: seen("Carbon", 700)); check("library opens", h, f"{ms:.0f} ms"); time.sleep(1.5)
    for id, kind, title in sql("select id,content_type,title from entries"):
        if was.get(id, kind) != kind: print(f"  now {kind}, was {was[id]}: {title[:30]!r}")
    print(sql("select content_type,count(*) from entries group by 1"))
    for n in range(int(os.environ.get("ROWS", 6))):
        time.sleep(2.2 if n in (0, 1) else 1.2); shot(h, f"rich-{n}.png"); key(h, 40)
    check("still running", app.alive)
finally: app.stop()
