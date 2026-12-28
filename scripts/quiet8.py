"""Deleting collections, open and locked, and the settings window's place on the taskbar. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
def typed(h, words):
    for c in words: key(h, u.VkKeyScanW(ord(c)) & 0xff); time.sleep(0.02)
def settle():
    'Until two looks in a row are the same, but for the blinking caret.'
    a = shot(h); end = time.time() + 3
    while time.time() < end:
        time.sleep(0.15); b = shot(h)
        if sum(abs(x - y) for x, y in zip(a.resize((90, 60)).convert("L").tobytes(), b.resize((90, 60)).convert("L").tobytes())) < 600: return
        a = b
def enter(words): settle(); typed(h, words); time.sleep(0.15); key(h, 13); time.sleep(0.3); settle()
def there(): return sql("select count(*) from collections where id='c1'")[0][0] == 1
def menu(row, rows=4): click(h, 132, 606, right=True); time.sleep(0.6); settle(); click(h, 212, {4: 592, 6: 564}[rows] + 28 * row); time.sleep(0.3); settle()
def kept(): return sql("select count(*) from entries where id in ('t3','t4')")[0][0]
try:
    start({}); app.stop(); seed(20, 2)
    for n in (3, 4): sql("insert into clip_collections(clip_id,collection_id) values(?,'c1')", f"t{n}")
    start({}); hotkey(2); h, _ = wait(lambda: seen("Carbon")); time.sleep(2.0)
    click(h, 120, 738); s, _ = wait(lambda: seen("Carbon settings"), 3); check("settings open", s)
    if s:
        style = u.GetWindowLongW(s, -20); check("settings have no taskbar button", style & 0x80 and not style & 0x40000, hex(style)); key(s, 27); time.sleep(0.5); check("Escape closes settings", not seen("Carbon settings"))
    menu(1); shot(h, "d-1.png"); enter("1234"); shot(h, "d-2.png"); enter("1234"); shot(h, "d-3.png"); key(h, 13); time.sleep(0.5); check("locked", sql("select pin_hash from collections where id='c1'")[0][0])
    click(h, 132, 118); time.sleep(0.3); menu(1, 6); click(h, 132, 606, right=True); time.sleep(0.6); shot(h, "d-locked-menu.png"); key(h, 27); time.sleep(0.3)
    # Locked, the menu has two rows: where deleting is once unlocked, there is nothing.
    menu(4); click(h, 212, 660); time.sleep(0.5); check("locked, there is no way to delete it", there())
    click(h, 132, 606); time.sleep(0.4); enter("9999"); enter("1234"); menu(6, 6); shot(h, "d-ask.png"); check("unlocked, one press only asks", there())
    click(h, 212, 660); time.sleep(0.8); shot(h, "d-end.png")
    check("then it goes", not there()); print(kept(), "of its 2 clips kept"); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
