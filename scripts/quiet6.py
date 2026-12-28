"""Forgetting a passcode, and the recovery code, in the running app, by mouse and keys alone. See quiet.py."""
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
import hashlib
def known(code, salt="0123456789abcdef"):
    'The real code is shown once and kept only as a hash; the test puts one it knows in its place. Copying the real one would take the clipboard.'
    sql("update collections set recovery_hash=?, recovery_salt=? where id='c1'", hashlib.sha256(f"{salt}:{code}".encode()).hexdigest(), salt)
OTHER = [float(x) for x in os.environ.get("OTHER", "0,0").split(",")]
try:
    start({}); app.stop(); seed(60, 3)
    for n in (3, 4): sql("insert into clip_collections(clip_id,collection_id) values(?,'c1')", f"t{n}")
    start({}); hotkey(2); h, _ = wait(lambda: seen("Carbon")); time.sleep(1.2)
    before = shot(h); click(h, 132, 606); moved, ms = wait(lambda: same(shot(h), before) > 6, 4); check("one click opens the collection", moved, f"{ms:.0f} ms"); inside = looks("s0-inside.png"); click(h, 132, 118); time.sleep(0.2)
    menu(1, 4); enter("1234"); enter("1234"); check("locked", locked()); looks("s1-code.png"); key(h, 13); time.sleep(0.4)
    first = sql("select recovery_hash from collections where id='c1'")[0][0]; known("ABCD1234EF567890")
    click(h, 132, 118); time.sleep(0.2); menu(1, 6); click(h, 132, 606); looks("s2-gate.png")
    if OTHER[0]:
        click(h, *OTHER); time.sleep(0.3); page = looks("s3-recover.png")
        enter("zzzz-1234-ef56-7890"); wrong = looks("s4-wrong.png"); check("a wrong recovery code keeps it shut", same(wrong, inside) > 6, f"{same(wrong, inside):.1f}")
        enter("abcd1234ef567890"); looks("s5-new.png"); enter("wxyz"); enter("wxyz"); looks("s6-newcode.png"); key(h, 13); time.sleep(0.4)
        check("the right one opens it, once a new passcode is set", same(looks("s7-open.png"), inside) < 4)
        now = sql("select recovery_hash from collections where id='c1'")[0][0]; check("a new recovery code replaces the used one", now not in (first, hashlib.sha256(b"0123456789abcdef:ABCD1234EF567890").hexdigest()))
        click(h, 132, 118); time.sleep(0.2); menu(1, 6); click(h, 132, 606); time.sleep(0.2); enter("1234"); check("the forgotten passcode no longer works", same(looks("s8-old.png"), inside) > 6)
        enter("wxyz"); check("the new passcode does", same(looks("s9-in.png"), inside) < 4)
    check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
