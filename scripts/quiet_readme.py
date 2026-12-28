"""The pictures in the README, of the app itself with made-up clips. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
CLIPS = [
    ("pic", "image", None, "figma.exe", 1), ("rel", "text", "# Release checklist\n\nEverything that has to be done **before Friday**.\n\n- [x] Update the change log\n- [x] Run the tests on Windows 10\n- [ ] Write to the first users\n\nThen build it with `sh scripts/release.sh`.", "obsidian.exe", 4),
    ("l", "link", "https://github.com/anomalyco/rune", "msedge.exe", 12), ("code", "code", "fn greet(name: &str) -> String {\n    let time = clock::now();\n    format!(\"Good {}, {name}\", time.part_of_day())\n}", "code.exe", 25),
    ("c", "color", "#E4572E", "figma.exe", 40), ("t", "text", "Overlay first, then the library", "slack.exe", 70), ("m", "email", "support@example.com", "outlook.exe", 95),
    ("s", "code", "SELECT name, total FROM orders WHERE total > 100;", "code.exe", 130), ("n", "text", "Pick up the parcel before 6", "whatsapp.exe", 180), ("w", "link", "https://example.com/design/notes", "msedge.exe", 230),
]
try:
    start({}); app.stop(); seed(0, 0)
    p = DATA / "media" / "pic.png"; p.parent.mkdir(exist_ok=True); im = Image.open(R / "assets/demo/liquid-metal.jpg"); im.save(p); w, hh = im.size
    for id, kind, text, exe, ago in CLIPS:
        c = {"id": id, "content_type": kind, "title": "Liquid metal study" if kind == "image" else text.split("\n")[0].lstrip("# ")[:60], "text_content": text, "source_app": exe, "file_size": len(text or "x")}
        if kind == "image": c |= {"image_path": str(p), "image_width": w, "image_height": hh, "file_size": p.stat().st_size, "name": "Liquid metal study"}
        sql(f"insert into entries({','.join(c)},created_at) values({','.join('?' * len(c))},strftime('%Y-%m-%d %H:%M:%f','now','localtime',?))", *c.values(), f"-{ago} minutes")
    start({}); time.sleep(1.5); hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(1); shot(h, "readme-1.png"); key(h, 40); time.sleep(0.6); shot(h, "readme-overlay.png"); key(h, 27); time.sleep(0.5)
    hotkey(2); h, _ = wait(lambda: seen("Carbon", 700)); time.sleep(1.2); shot(h, "readme-library.png"); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
