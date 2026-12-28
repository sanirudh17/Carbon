"""A type's own time in Settings, Storage: added from its list, changed, taken away. LOOK names the pictures. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
L = os.environ.get("LOOK", "dark"); X, T, B = 60, 32, 88
def kept(): return json.loads((DATA / "settings.json").read_text()).get("retention_by_type") or {}
try:
    start({}); app.stop(); seed(20, 2); start({}); time.sleep(2.5); hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(0.8); r = next(z[3] for z in windows() if z[0] == h); H = (r[3] - r[1]) / scale(h)
    click(h, 120, H - 114); s, _ = wait(lambda: seen("Carbon settings")); time.sleep(0.8); click(s, X + 80, T + 92 + 6 * 33.6); time.sleep(0.8)
    click(s, X + 794, T + 203); time.sleep(0.8); shot(s, f"n-{L}-types.png"); click(s, X + 754, T + 325); time.sleep(0.8); a = kept(); check("a type gets its own time", a == {"image": 30}, a)
    shot(s, f"n-{L}-days.png"); click(s, X + 730, T + 345); time.sleep(0.8); b = kept(); check("the time changes", b == {"image": 7}, b)
    click(s, X + 731, T + 278); time.sleep(0.8); check("and is taken away again", not kept(), kept()); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
