"""Text in an image, the paste stack by drag, and Fit / 100% without a flash. See quiet.py."""
import os; os.environ.setdefault("CARBON_OCR", str(__import__("pathlib").Path(__file__).resolve().parent.parent / "assets/ocr"))
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
from PIL import ImageFont
def at(i, x, y): k = scale(h); return i.getpixel((int(x * k), int(y * k)))
def drag(x, y, dy):
    k = lambda y: point(h, x, y)
    u.PostMessageW(h, 0x200, 0, k(y)); time.sleep(0.05); u.PostMessageW(h, 0x201, 1, k(y))
    for i in range(1, 9): u.PostMessageW(h, 0x200, 1, k(y + dy * i / 8)); time.sleep(0.015)
    shot(h, "r-lift.png"); u.PostMessageW(h, 0x200, 1, k(y + dy)); u.PostMessageW(h, 0x202, 0, k(y + dy)); time.sleep(0.4)
try:
    start({}); app.stop(); seed(20, 3)
    i = Image.new("RGB", (1800, 1000), "white"); ImageDraw.Draw(i).text((120, 380), "Invoice 4821 is paid", font=ImageFont.truetype("arial.ttf", 150), fill="black"); p = DATA / "media/p0.png"; i.save(p)
    sql("update entries set image_width=1800, image_height=1000 where id='p0'")
    start({}); time.sleep(1.5); hotkey(2); h, _ = wait(lambda: seen("Carbon", 1000)); time.sleep(0.8); print("library", shot(h).size)
    key(h, 40); wait(lambda: (lambda p: p[1] > p[0] + 60 and p[1] > p[2] + 40)(at(shot(h), 1000, 270)), 3); time.sleep(0.3); first = at(shot(h), 1000, 270); print("starts from", first)
    # The picture is green all through its middle: any other colour there on the way is a flash.
    for name, x in (("100%", 1055), ("Fit", 1012)):
        click(h, x, 557); looks = []; t = time.time()
        while time.time() - t < 0.7: looks.append(at(shot(h), 1000, 270))
        shot(h, f"r-{name.strip('%')}.png"); worst = max(max(abs(a - b) for a, b in zip(x, first)) for x in looks); check(f"to {name} without a flash", worst < 30, f"{len(looks)} looks, largest change {worst}")
    def menu(y, down):
        'Opens the menu of the row there and takes the item that many rows down.'
        click(h, 420, y, right=True); time.sleep(0.3)
        for _ in range(down): key(h, 40); time.sleep(0.03)
        key(h, 13); time.sleep(0.35)
    room = 0
    for n in (3, 4, 5): menu(129 + 36 * n + room, 2); room = 55 + 5 * min(n - 3, 2)
    shot(h, "r-queued.png"); click(h, 420, 103); time.sleep(0.4); a = shot(h, "r-stack.png")
    drag(420, 140, 80); b = shot(h, "r-moved.png")
    check("a row of the stack moves by dragging", __import__("PIL.ImageChops").ImageChops.difference(a, b).getbbox())
    key(h, 27); time.sleep(0.3); menu(129 + room, 4); time.sleep(3.0); shot(h, "r-ocr.png")
    check("the words are kept with the picture", "4821" in str(sql("select ocr_text from entries where id='p0'")), sql("select ocr_text from entries where id='p0'")); check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
