"""A shortcut another app holds is taken over when that app lets go. See quiet.py."""
import os, pathlib; os.environ["CARBON_SET"] = '{"quick_hotkey":"Ctrl+Alt+Shift+F5","enlarged_hotkey":"Ctrl+Alt+Shift+F6"}'
exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
try:
    check("the keys are held by someone else", u.RegisterHotKey(None, 1, 7, 0x74) and u.RegisterHotKey(None, 2, 7, 0x75))
    start({}); time.sleep(3.0); check("Carbon runs without them", app.alive and not hotkey(1))
    u.UnregisterHotKey(None, 1); u.UnregisterHotKey(None, 2); time.sleep(3.0)
    check("and has them once they are free", hotkey(1)); h, _ = wait(lambda: seen("Carbon"), 3); check("the overlay opens", h); check("nobody else can take them", not u.RegisterHotKey(None, 1, 7, 0x74)); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
