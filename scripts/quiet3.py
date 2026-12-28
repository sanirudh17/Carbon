"""Collections and passcodes in the running app, by mouse and keys alone. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
def typed(h, words):
    for c in words: key(h, u.VkKeyScanW(ord(c)) & 0xff); time.sleep(0.02)
def locked(): return sql("select pin_hash is not null and pin_hash<>'' from collections where id='c1'")[0][0]
def menu(row, rows): 'The menu opens under the pointer.'; click(h, 132, 606, right=True); time.sleep(0.3); click(h, 212, {4: 592, 6: 564}[rows] + 28 * row); time.sleep(0.35)
def enter(words): typed(h, words); time.sleep(0.1); key(h, 13); time.sleep(0.45)
def looks(name):
    global ok
    time.sleep(0.4); i = shot(h, name)
    if i.convert("L").getextrema()[1] < 40 or not seen("Carbon"): ok = False; print("FAIL the window is gone at", name, flush=True)
    return i
def same(a, b): return sum(abs(x - y) for x, y in zip(a.resize((90, 60)).convert("L").tobytes(), b.resize((90, 60)).convert("L").tobytes())) / 5400
try:
    start({}); app.stop(); seed(60, 3); print(sql("select sql from sqlite_master where name='clip_collections'")[0][0][:160])
    for n in (3, 4): sql("insert into clip_collections(clip_id,collection_id) values(?,'c1')", f"t{n}")
    start({}); hotkey(2); h, _ = wait(lambda: seen("Carbon")); time.sleep(1.2)
    click(h, 132, 606); time.sleep(0.06); shot(h, "q0-moving.png"); inside = looks("p0-inside.png"); click(h, 132, 118); time.sleep(0.2)
    click(h, 132, 606, right=True); time.sleep(0.3); looks("p1-menu.png"); key(h, 27); time.sleep(0.2)
    menu(1, 4); looks("p2-choose.png"); enter("1234"); looks("p3-again.png"); enter("9999"); looks("p4-differ.png"); check("two different passcodes set nothing", not locked())
    enter("1234"); enter("1234"); looks("p5-code.png"); key(h, 13); time.sleep(0.4); check("a passcode locks the collection", locked())
    click(h, 132, 118); time.sleep(0.2); menu(1, 6); time.sleep(0.2); click(h, 132, 606); gate = looks("p6-gate.png")
    enter("9999"); wrong = looks("p7-wrong.png"); check("a wrong passcode keeps it shut", same(wrong, gate) < 6 and same(wrong, inside) > 6, f"{same(wrong, gate):.1f} {same(wrong, inside):.1f}")
    enter("1234"); opened = looks("p8-open.png"); check("the right passcode opens it", same(opened, inside) < 4, f"{same(opened, inside):.1f}")
    menu(2, 6); looks("p9-prove.png"); enter("1234"); enter("abcd"); enter("abcd"); looks("p10-changed.png")
    click(h, 132, 118); time.sleep(0.2); menu(1, 6); click(h, 132, 606); time.sleep(0.2); enter("1234"); old = looks("p11-old.png"); check("the old passcode stops working", same(old, inside) > 6, f"{same(old, inside):.1f}")
    enter("abcd"); check("the new passcode opens it", same(looks("p12-new.png"), inside) < 4)
    menu(3, 6); looks("p13-remove.png"); enter("abcd"); check("the passcode can be removed", not locked()); looks("p14-end.png"); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
