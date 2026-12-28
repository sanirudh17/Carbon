"""A reminder whose time comes while the computer sleeps: the app is stopped as Windows stops it, over that time, and let go again. See quiet.py."""
import pathlib; exec((pathlib.Path(__file__).parent / "quiet.py").read_text(encoding="utf-8").replace("__file__", repr(str(pathlib.Path(__file__)))))
import datetime
nt = ctypes.windll.ntdll
def toasts(): f = DATA / "toasts.txt"; return f.read_text(encoding="utf-8") if f.exists() else ""
try:
    start({}); time.sleep(1.5); app.stop()
    at = datetime.datetime.now() + datetime.timedelta(seconds=9)
    sql("insert into entries(id,content_type,title,text_content,source_app,created_at,file_size,remind_at) values('slept','text','Call the bank','Call the bank','Slack.exe',datetime('now','localtime'),13,?)", at.strftime("%Y-%m-%d %H:%M:%S"))
    start({}); time.sleep(2.5)
    check("nothing is said early", "Call the bank" not in toasts(), toasts())
    H = wt.HANDLE(app.pi.p)
    nt.NtSuspendProcess(H); time.sleep(16); late = (datetime.datetime.now() - at).total_seconds()
    check("asleep it says nothing", "Call the bank" not in toasts() and late > 4, late)
    nt.NtResumeProcess(H); t = time.time()
    got, _ = wait(lambda: "Call the bank" in toasts(), 20); check("awake again, it says so", got, f"{time.time() - t:.1f} s after waking")
    time.sleep(17); check("and only once", toasts().count("Call the bank") == 1, toasts())
    check("still running", app.alive)
finally:
    if app: app.stop()
    u.CloseDesktop(desk)
sys.exit(not ok)
