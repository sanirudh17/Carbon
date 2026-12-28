"""A preview is sharp from the first frame: striped pictures, whose small copies are a blur, are gone through quickly while the preview is
filmed. No frame may show the blur. 40 pictures, so that most aren't in memory, forwards and back, in jumps no reading ahead foresees."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
import numpy as np, threading
COPY = os.environ.get("COPY")
def striped(n):
    a = np.zeros((1440, 2560, 3), np.uint8); a[:] = (255, 255, 255); x = (np.arange(2560) // 40) % 2 == 0; a[:, x] = (n * 5, 0, 60); return Image.fromarray(a)
try:
    start({}); app.stop(); seed(300, 0); media = DATA / "media"; media.mkdir(exist_ok=True)
    for n in range(40): striped(n).save(media / f"s{n}.png", compress_level=1); sql("insert into entries(id,content_type,title,image_path,image_width,image_height,source_app,created_at,file_size) values(?,?,?,?,?,?,?,strftime('%Y-%m-%d %H:%M:%f','now','localtime',?),?)", f"s{n}", "image", f"Stripes {n}", str(media / f"s{n}.png"), 2560, 1440, "snippingtool.exe", f"-{(n + 1) * 0.5:.1f} seconds", 1000)  # all newer than the notes, also after midnight, when those are close together
    start({}); time.sleep(3); hotkey(1); h, _ = wait(lambda: seen("Carbon")); time.sleep(0.8); shot(h, "_sharp.png"); k = scale(h); i = np.asarray(shot(h).convert("L")).astype(int)
    # The preview is where the stripes are.
    edges = (abs(np.diff(i, axis=1)) > 90); y = int(np.argmax(edges.sum(1))); xs = np.where(edges[y])[0]; x0, x1 = xs.min(), xs.max(); check("the preview shows the stripes", x1 - x0 > 200 * k and len(xs) > 20, f"{x0}-{x1} at {y}, {len(xs)} edges")
    film, on = [], True
    def look(): i = np.asarray(shot(h).convert("L"))[y - 6:y + 7, x0 + 12:x1 - 12].astype(int); return float((abs(np.diff(i, axis=1)) > 90).sum(1).mean())
    full = look()
    def camera():
        u.SetThreadDesktop(desk)
        while on:
            film.append((time.time(), look()))
            if len(film) > 40 and film[-1][1] < full * 0.6 and not (OUT / "_blur.png").exists(): shot(h, "_blur.png"); print("blurred: visible", bool(seen("Carbon")), "at frame", len(film), flush=True)
    (OUT / "_blur.png").unlink(missing_ok=True)
    c = threading.Thread(target=camera); c.start(); slow = []
    def go(vk, times, gap):
        for _ in range(times): key(h, vk); time.sleep(gap)
        t = time.time(); u.SendMessageTimeoutW(h, 0, 0, 0, 2, 4000, ctypes.byref(ctypes.c_size_t())); slow.append((time.time() - t) * 1000)
    for vk, times, gap in [(40, 12, 0.0), (40, 10, 0.05), (40, 12, 0.0), (38, 30, 0.0), (40, 30, 0.03), (38, 33, 0.01), (40, 20, 0.0)][:int(os.environ.get("RUNS", 9))]: go(vk, times, gap); time.sleep(0.5)
    on = False; c.join(); v = [x for _, x in film]; blur = [round(x, 1) for x in v if x < full * 0.6]
    check("every frame of the preview is sharp", len(v) > 60 and not blur, f"{len(blur)} of {len(v)} frames blurred, sharp is {full:.0f} edges, {blur[:12]}; after each run of keys the app answers in {[round(x) for x in slow]} ms"); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
