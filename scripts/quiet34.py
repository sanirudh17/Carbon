"""After ten idle seconds, a search that jumps to a picture no reading ahead foresees: how long the window is busy, and whether what
it shows is sharp. IDLE= seconds, 0 to compare. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
import numpy as np
IDLE = float(os.environ.get("IDLE", 10))
def striped(n): a = np.random.default_rng(n).integers(0, 90, (1440, 2560, 3), np.uint8); x = (np.arange(2560) // 40) % 2 == 0; a[:, x] += 160; return Image.fromarray(a)
def char(h, c): u.PostMessageW(h, 0x102, ord(c), 0)
def opened():
    hotkey(1); h, ms = wait(lambda: seen("Carbon")); time.sleep(0.6); return h, ms
def shut(h): [(key(h, 27), time.sleep(0.4)) for _ in range(3) if seen("Carbon")]
try:
    start({}); app.stop(); seed(100, 0); media = DATA / "media"; media.mkdir(exist_ok=True)
    for n in range(10, 28): striped(n).save(media / f"s{n}.png", compress_level=1); sql("insert into entries(id,content_type,title,image_path,image_width,image_height,source_app,created_at,file_size) values(?,?,?,?,?,?,?,datetime('now','localtime',?),?)", f"s{n}", "image", f"Stripes {n}", str(media / f"s{n}.png"), 2560, 1440, "snippingtool.exe", f"-{(n + 1) * 0.02:.2f} minutes", 1000)
    start({}); time.sleep(9); h, _ = opened()
    for _ in range(19): key(h, 40); time.sleep(0.12)
    shut(h); busy, edges, opens = [], [], []
    for n in (17, 24, 20, 26):
        time.sleep(IDLE); h, ms = opened(); opens.append(round(ms))
        for c in f"stripes {n}"[:-1]: char(h, c); time.sleep(0.12)
        time.sleep(0.3); char(h, str(n)[-1]); busy.append(round(stall(h, 0.4))); i = np.asarray(shot(h, f"_idle{n}.png").convert("L")).astype(int); edges.append(int((abs(np.diff(i, axis=1)) > 60).sum(1).max())); shut(h)
    print("opens in", opens, "ms; busy", busy, "ms; edges", edges); check("the picture shown is sharp", min(edges) > 40, edges); check("the window answers within a frame or two", max(busy) < 60, busy); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
