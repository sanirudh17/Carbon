"""Every row of the actions menu, on every kind of clip, chosen with the keys, and what came of it. PART picks the clips. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
import base64, urllib.parse
PART = os.environ.get("PART", "text"); os.environ["CARBON_OCR"] = str(R / "assets/ocr")
def write(h, words):
    for ch in words: u.PostMessageW(h, 0x102, ord(ch), 0); time.sleep(0.008)
    time.sleep(0.25)
def held(h, vk, *mods):
    # The app reads Ctrl and Shift from its own keyboard state, so they are set there.
    t = u.GetWindowThreadProcessId(wt.HWND(h), None); me = k32.GetCurrentThreadId(); u.AttachThreadInput(me, t, True); s = (ctypes.c_ubyte * 256)(); u.GetKeyboardState(s)
    for m in mods: s[m] = 0x80
    u.SetKeyboardState(s); key(h, vk); time.sleep(0.12)
    for m in mods: s[m] = 0
    u.SetKeyboardState(s); u.AttachThreadInput(me, t, False)
ctrl = lambda h, vk: held(h, vk, 0x11, 0xA2)
def lines(name): f = DATA / name; return f.read_text(encoding="utf-8").splitlines() if f.exists() else []
def did(): return [tuple(l.split("\t", 1)) for l in lines("did.txt")]
def board(): return [json.loads(l) for l in lines("clipboard.jsonl")]
def row(id, *c): r = sql(f"select {','.join(c)} from entries where id=?", id); return r[0] if len(c) > 1 and r else r[0][0] if r else None
def dialog():
    for h, t, v, r in windows():
        b = ctypes.create_unicode_buffer(40); u.GetClassNameW(wt.HWND(h), b, 40)
        if v and b.value == "#32770": return h
def overlay():
    for _ in range(4):
        if h := seen("Carbon"): return h
        hotkey(1); h, _ = wait(lambda: seen("Carbon"), 3); time.sleep(0.25)
        if seen("Carbon"): return h
    raise RuntimeError("the overlay doesn't open")
MENU = DATA / "menu.json"
def menu(h):
    MENU.unlink(missing_ok=True); ctrl(h, 0x4B); wait(MENU.exists, 2); time.sleep(0.12); return now()
def now():
    for _ in range(20):
        try: return json.loads(MENU.read_text(encoding="utf-8"))
        except (ValueError, OSError): time.sleep(0.02)
    return {"rows": [], "page": None, "sel": 0, "id": None}
def fresh(name, snip=False):
    'The overlay with only this clip in it.'
    for _ in range(6):
        if not (h := seen("Carbon")): break
        key(h, 27); time.sleep(0.12)
    h = overlay(); time.sleep(0.2)
    if snip: key(h, 9); time.sleep(0.25)
    write(h, name); return h
PAGES = {"Formats": "Formats", "More": "More", "Collections": "Collect", "Remind": "Remind"}
def to(h, action):
    'Goes to a row with the arrow keys.'
    m = now(); names = [r[1] for r in m["rows"]]
    if action not in names: return False
    for _ in range((names.index(action) - m["sel"]) % len(names)): key(h, 40); time.sleep(0.03)
    time.sleep(0.1); return now()["rows"][now()["sel"]][1] == action
def choose(h, path):
    menu(h)
    for step in path:
        if not to(h, step): return False
        MENU.unlink(missing_ok=True) if step in PAGES.values() else None; key(h, 13); time.sleep(0.25)
        if step in PAGES.values(): wait(MENU.exists, 2); time.sleep(0.1)
    return True
def paths(h, name):
    'All that the menu offers, with the way there.'
    out, todo = [], [()]
    while todo:
        way = todo.pop(0); want = next((p for p, a in PAGES.items() if way and a == way[-1]), "Actions")
        # A key lost here would invent rows that don't exist, so the page has to be the one asked for.
        for _ in range(4):
            choose(h, way); m = now()
            if m["page"] == want: break
            h = fresh(m["id"] or name)
        for name, a in m["rows"]:
            if a in PAGES.values(): todo.append(way + (a,))
            else: out.append((way + (a,), name))
        for _ in range(4):
            if MENU.exists(): key(h, 27); time.sleep(0.05)
            if len(way) < _ + 1: break
        time.sleep(0.1)
    return out
WORDS = "Rune says hello world, a café costs 4 € & more"
LOG = "\n".join(f"   Compiling thing-{n} v0.1.{n}" for n in range(14)) + "\nerror[E0382]: borrow of moved value: `x`\n --> src/main.rs:4:20\n  |\n4 |     println!(\"{x}\");\n  |                ^ value borrowed here after move\n\nerror: could not compile `app` (bin \"app\") due to 1 previous error\n"
CLIPS = {
    "text": [("aaone", "text", WORDS, {}), ("aajson", "text", '{"b":1,"a":[1,2]}', {}), ("aab64", "text", "aGVsbG8gdGhlcmU=", {})],
    "web": [("bblink", "link", "https://example.com/a?b=c%20d", {}), ("bbmail", "email", "maya@example.com", {}), ("bbpage", "text", "Words from a page", {"source_url": "https://example.com/story"})],
    "rich": [("ccrich", "rich_text", "Big news\nToday", {"html_content": "<h1>Big news</h1><p>Today</p>"}), ("cccode", "code", "fn main() {\n    println!(\"hi\");\n}", {}), ("cccolor", "color", "#3366ff", {})],
    "log": [("ddlog", "text", LOG, {}), ("ddlist", "text", "milk\neggs\nbread\nsalt", {}), ("ddkey", "text", "sk-example-this-is-not-a-real-key", {"is_sensitive": 1})],
    "files": [("eepic", "image", None, {"source_url": "https://example.com/pic", "qr_content": "https://qr.example.com"}), ("eefile", "file", None, {})],
    "snip": [],
}
def kept(name, kind, text, more):
    c = {"id": name, "content_type": kind, "title": (text or name).split("\n")[0][:60], "name": name, "text_content": text, "source_app": "msedge.exe", "file_size": len(text or "x")} | more
    if kind == "image": p = DATA / "media" / f"{name}.png"; shutil.copy(R / "target/tables/grid.png", p); w, hh = Image.open(p).size; c |= {"image_path": str(p), "image_width": w, "image_height": hh}
    if kind == "file": p = DATA / "report one.txt"; p.write_text("x"); c |= {"file_paths": json.dumps([str(p)]), "title": "report one.txt"}
    sql(f"insert into entries({','.join(c)},created_at) values({','.join('?' * len(c))},datetime('now','localtime'))", *c.values())
def title(t): return " ".join(w[:1].upper() + w[1:].lower() for w in t.split(" "))
def expected(a, t, more):
    'What has to be on the clipboard after an action, where that is plain to say. None: anything; False: it can\'t work.'
    try:
        return {"Paste": t, "Copy": t, "Format(0)": None, "Format(1)": None, "Format(2)": (json.loads(t) if t[:1] in "[{" else False), "Format(3)": t.upper(), "Format(4)": t.lower(), "Format(5)": None, "Format(6)": base64.b64encode(t.encode()).decode(),
                "Format(7)": None, "Format(8)": None, "Format(9)": urllib.parse.unquote(t), "Quote": f"{t}\n\n{more.get('source_url')}"}.get(a)
    except ValueError: return False
bad, tried = [], 0
def result(name, way, label, good, info=""):
    global tried; tried += 1
    if not good: bad.append((name, label, way[-1])); print("FAIL", name, "|", label, "|", way[-1], "|", str(info)[:400], flush=True)
def go(name, kind, text, more, way, label):
    a = way[-1]; h = fresh(name); before, was = len(board()), len(did()); r0 = row(name, "is_pinned", "remind_at", "name", "text_content")
    # A key posted while the PC is busy can get lost on the way there. Nothing was chosen yet, so once more; a row that is really gone fails again.
    if not choose(h, way):
        print("again:", name, label, flush=True); h = fresh(name)
        if not choose(h, way): return result(name, way, label, False, ("not reached", now()))
    time.sleep(0.35); new, said = board()[before:], did()[was:]; notes = [x[1] for x in said if x[0] == "note"]
    def shut():
        for _ in range(3): key(overlay(), 27); time.sleep(0.15)
    if a in ("Paste", "PlainText", "Copy", "PasteError", "Quote", "PastePath") or a.startswith("Format("):
        if kind == "image" and a in ("Paste", "Copy"): return result(name, way, label, new and new[-1]["type"] == "image" and new[-1]["image"], (new, notes))
        if kind == "file" and a in ("Paste", "Copy"): return result(name, way, label, new and new[-1]["files"], (new, notes))
        if a == "PastePath": return result(name, way, label, new and name in new[-1]["text"], (new, notes))
        if a == "PasteError": return result(name, way, label, new and new[-1]["text"].startswith("error[E0382]") and "Compiling" not in new[-1]["text"], (new, notes))
        want = expected(a, text, more); got = new[-1]["text"] if new else None
        if want is False or a == "Format(7)" and name != "aab64": return result(name, way, label, bool(notes) or got, "neither done nor said why")
        if a == "Format(7)": want = "hello there"
        if a == "Format(1)" and name == "ccrich": return result(name, way, label, got and got.startswith(("# Big news", "Big news\n==")), got)
        if a == "Format(2)": got = json.loads(got) if got else None
        result(name, way, label, got is not None and (want is None or got == want), (got, "want", want, notes)); kinds.setdefault(a, []).append((name, got)); return
    if a == "TypeOut": return result(name, way, label, any(x == ("type", (text or "").replace("\n", "\\n")) for x in said) or (kind == "image" and any(x[0] == "type" for x in said)), said)
    if a == "Queue": h = fresh(name); m = menu(h); on = any(r == ["Remove from paste stack", "Queue"] for r in m["rows"]); to(h, "Queue"); key(h, 13); time.sleep(0.3); h = fresh(name); off = any(r == ["Add to paste stack", "Queue"] for r in menu(h)["rows"]); return result(name, way, label, on and off, (on, off))
    if a in ("OpenLink", "OpenPage"): return result(name, way, label, ("link", text if a == "OpenLink" else more["source_url"]) in said, said)
    if a == "Reveal": return result(name, way, label, any(x[0] == "folder" for x in said), said)
    if a == "ReadText": x, _ = wait(lambda: row(name, "ocr_text"), 15); time.sleep(0.4); shot(overlay(), f"m-{name}-read.png"); shut(); return result(name, way, label, x and "North" in x, x)
    if a == "Table": x, _ = wait(lambda: row(name, "table_json"), 15); time.sleep(0.3); shut(); return result(name, way, label, x and "1,204" in x, x)
    if a == "CopyRead": return result(name, way, label, new, new)
    if a in ("CopyFound", "CopyQr"): return result(name, way, label, new and new[-1]["text"] and (a != "CopyQr" or new[-1]["text"] == more["qr_content"]), (new, notes))
    if a == "Inspect": h = overlay(); time.sleep(0.3); shot(h, f"m-{name}-inside.png"); key(h, 27); time.sleep(0.5); there = seen("Carbon"); shut(); return result(name, way, label, there, "Escape closed the overlay, so nothing was open in it")
    if a == "Jump": m = menu(overlay()); shut(); return result(name, way, label, m["id"] == name and not any(r[1] == "Jump" for r in allrows(m)), m["id"])
    if a == "Edit": h = overlay(); write(h, "New. "); shot(h, f"m-{name}-edit.png"); shut(); time.sleep(0.4); x = row(name, "text_content"); sql("update entries set text_content=?, html_content=?, content_type=? where id=?", text, more.get("html_content"), kind, name); return result(name, way, label, x != text and "New. " in x, x[:80])
    if a == "Favorite": x = row(name, "is_pinned"); h = fresh(name); choose(h, way); time.sleep(0.3); return result(name, way, label, x != r0[0] and row(name, "is_pinned") == r0[0], (r0[0], x))
    if a == "Into": x = sql("select count(*) from clip_collections where clip_id=?", name)[0][0]; return result(name, way, label, x == 1, x)
    if a == "New": h = overlay(); write(h, f"Box {name}"); key(h, 13); time.sleep(0.5); x = sql("select count(*) from clip_collections l join collections c on c.id = l.collection_id where l.clip_id=? and c.name=?", name, f"Box {name}")[0][0]; return result(name, way, label, x == 1, x)
    if a.startswith("RemindAt"): x = row(name, "remind_at"); h = fresh(name); ok2 = choose(h, ("More", "Remind", "RemindNone")) or choose(fresh(name), ("More", "Remind", "RemindNone")); time.sleep(0.3); return result(name, way, label, x and ok2 and not row(name, "remind_at"), (x, ok2, row(name, "remind_at")))
    if a == "RemindPick": h = overlay(); write(h, "tomorrow 9am"); key(h, 13); time.sleep(0.4); x = row(name, "remind_at"); sql("update entries set remind_at=null where id=?", name); return result(name, way, label, x and x.endswith("09:00:00"), x)
    if a == "SaveSnippet": n = sql("select count(*) from snippets")[0][0]; h = overlay(); shot(h, f"m-{name}-snip.png"); ctrl(h, 13); time.sleep(0.5); x = sql("select content from snippets order by rowid desc limit 1"); return result(name, way, label, sql("select count(*) from snippets")[0][0] == n + 1 and (not text or x[0][0].strip() == text.strip()), x)
    if a == "SaveFile": d, _ = wait(dialog, 6); time.sleep(0.4); d and u.PostMessageW(d, 0x10, 0, 0); wait(lambda: not dialog(), 4); time.sleep(0.3); return result(name, way, label, d)
    if a == "Rename": h = overlay(); ctrl(h, 0x41); write(h, f"{name} Zed"); key(h, 13); time.sleep(0.4); x = row(name, "name"); return result(name, way, label, x == f"{name} Zed", x)
    if a == "Split": wait(lambda: did()[was:], 2); return result(name, way, label, any(("2 pieces" if name == "ccrich" else "4 pieces") in n for n in notes), (notes, said))
    if a == "Delete":
        gone = row(name, "id") is None; h = overlay(); shot(h, f"m-{name}-gone.png"); time.sleep(6.2); m = menu(h); offers = any(r[1] == "Undo" for r in m["rows"]); to(h, "Undo"); key(h, 13); time.sleep(0.5)
        back = row(name, "id"); return result(name, way, label + " and Undo delete", gone and offers and back == name, (gone, offers, back, m["rows"]))
    result(name, way, label, False, "this test doesn't know it")
def allrows(m):
    'The rows on the page More as well.'
    out = list(m["rows"])
    if any(r[1] == "More" for r in out): h = overlay(); to(h, "More"); key(h, 13); time.sleep(0.25); out += now()["rows"]
    return out
kinds = {}
def snippets():
    sql("insert into snippets(id,name,keyword,content,tags) values('s1','zzsig',';sig','Kind regards,\nMaya','[]')"); start({}); time.sleep(1); overlay(); time.sleep(0.6)
    for a, label in [("Paste", "Paste"), ("TypeOut", "By typing"), ("Copy", "Copy"), ("Edit", "Edit"), ("Duplicate", "Duplicate"), ("Delete", "Delete")]:
        h = fresh("zzsig", True); before, was = len(board()), len(did()); way = (a,)
        if not choose(h, way): result("snippet", way, label, False, now()); shot(h, "m-snippet.png"); continue
        time.sleep(0.7); new, said = board()[before:], did()[was:]; n = sql("select count(*) from snippets")[0][0]
        if a in ("Paste", "Copy"): result("snippet", way, label, new and new[-1]["text"] == "Kind regards,\nMaya", new)
        if a == "TypeOut": result("snippet", way, label, any(x[0] == "type" for x in said), said)
        if a == "Edit": h = overlay(); shot(h, "m-snippet-edit.png"); key(h, 27); time.sleep(0.4); result("snippet", way, label, True)
        if a == "Duplicate": result("snippet", way, label, sql("select count(*) from snippets where name='zzsig copy'")[0][0] == 1, n); sql("delete from snippets where id<>'s1'"); app.stop(); start({}); time.sleep(1); overlay(); time.sleep(0.5)
        if a == "Delete": h = overlay(); gone = n == 0; m = menu(h); shot(h, "m-snippet-undo.png"); to(h, "Undo"); key(h, 13); time.sleep(0.5); result("snippet", way, label + " and Undo delete", gone and sql("select count(*) from snippets")[0][0] == 1, (n, m["rows"]))
    # Several clips at once, which only the library can pick.
    app.stop(); [kept(f"many{n}", "text", f"many words {n}", {}) for n in range(3)]; start({}); time.sleep(1); hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(0.8)
    for a in ("Queue", "Copy", "Favorite", "Delete"):
        ctrl(h, 0x41); time.sleep(0.4); shot(h, f"m-many-{a}.png"); before, was = len(board()), len(did()); m = menu(h); ok3 = to(h, a); label = dict((b, x) for x, b in m["rows"]).get(a, a); key(h, 13); time.sleep(0.5); new, said = board()[before:], did()[was:]; left = sql("select count(*), sum(is_pinned) from entries where id like 'many%'")[0]
        if a == "Copy": result("three clips", (a,), label, new and new[-1]["text"].count("many words") == 3, new)
        elif a == "Queue": result("three clips", (a,), label, any("3 clips" in x[1] for x in said), said)
        elif a == "Favorite": result("three clips", (a,), label, left == (3, 3), left)
        else:
            if left[0] == 3: key(h, 13); time.sleep(0.4); left = sql("select count(*), sum(is_pinned) from entries where id like 'many%'")[0]
            m = menu(h); to(h, "Undo"); key(h, 13); time.sleep(0.5); back = sql("select count(*), sum(is_pinned) from entries where id like 'many%'")[0]; result("three clips", (a,), label + " and Undo delete", left[0] == 0 and back == (3, 3), (left, back, m["rows"]))
try:
    start({}); app.stop(); (DATA / "media").mkdir(exist_ok=True); sql("insert into collections(id,name,color) values('c1','Quiet','#93abff')")
    if PART == "snip": snippets()
    else:
        MINE = CLIPS.get(PART) or [x for v in CLIPS.values() for x in v if x[0] == PART]
        for x in MINE: kept(*x)
        start({}); time.sleep(1); overlay(); time.sleep(0.6)
        for x in MINE:
            h = fresh(x[0]); m = menu(h); check(f"{x[0]} is the one", m["id"] == x[0], m["id"]); shot(h, f"m-{x[0]}.png"); key(h, 27); time.sleep(0.15); offers = paths(h, x[0]); print("  ", len(offers), "rows:", ", ".join(l for _, l in offers), flush=True)
            for way, label in sorted(offers, key=lambda o: o[0][-1] == "Delete"):
                if way[-1] != "RemindNone": go(*x, way, label)
        for a, got in kinds.items(): print("  ", a, [(n, (str(g) or "")[:70]) for n, g in got])
    check(f"every row does what it says ({tried} tried)", tried > 5 and not bad, bad); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
