//! The web page a browser shows, for what is copied from it. Browsers tell the page only with formatted text, so for
//! a screenshot or plain words the page itself is asked where it is, the way screen readers do.
use crate::{Bus, Event, db::DbState, spot::{Area, Dots, Shown, Thing, shared}};
use std::{sync::{Arc, Mutex, OnceLock, mpsc::{Sender, channel}}, time::Duration};
use windows::{Win32::{Foundation::{HWND, RECT}, System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx}, UI::{Accessibility::*, WindowsAndMessaging::GetWindowTextW}}, core::{Interface, VARIANT}};

const BROWSERS: [&str; 18] = ["chrome", "msedge", "firefox", "brave", "opera", "opera_gx", "vivaldi", "arc", "zen", "thorium", "chromium", "librewolf", "waterfox", "dia", "comet", "helium", "floorp", "ungoogled"];
pub fn is_browser(exe: &str) -> bool { let x = exe.to_lowercase(); BROWSERS.contains(&x.strip_suffix(".exe").unwrap_or(&x)) }

/// A private window says so in its title, in the language of the browser. A page that is only about such windows is
/// left out too, which does no harm.
fn is_private(title: &str) -> bool {
    let x = title.to_lowercase();
    ["incognito", "inprivate", "private browsing", "private window", "inkognito", "incógnito", "anónima", "anônima", "navigation privée", "navigation privee", "privater modus", "privates fenster", "navegación privada", "navegação privada", "in incognito", "navigazione anonima", "privénavigatie", "инкогнито", "приватн", "シークレット", "プライベート", "无痕", "無痕", "隐身", "시크릿", "गुप्त"].iter().any(|w| x.contains(w))
}

/// Which of a window's pages is meant: the one that has the keyboard, else the largest. A panel beside it is smaller,
/// and a frame inside it too.
fn choose(pages: &[(String, RECT, bool)]) -> Option<usize> {
    let size = |r: &RECT| i64::from((r.right - r.left).max(0)) * i64::from((r.bottom - r.top).max(0));
    (0..pages.len()).filter(|n| size(&pages[*n].1) > 0 && crate::work::web_address(&pages[*n].0).is_some()).max_by_key(|n| (pages[*n].2, size(&pages[*n].1)))
}
/// Whether nothing of what is copied in this window may say where it is from.
pub fn is_private_window(window: isize) -> bool { is_private(&title(window)) }
fn title(window: isize) -> String {
    let mut b = [0u16; 512];
    // SAFETY: the buffer outlives the call.
    let n = unsafe { GetWindowTextW(HWND(window as *mut _), &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}
/// A title without what counts up in it, such as messages that nobody read yet.
fn name(title: &str) -> String { title.chars().filter(|c| c.is_alphabetic()).collect() }
fn area(r: RECT) -> Area { [r.left, r.top, r.right, r.bottom] }

struct Page { address: String, at: Area, doc: IUIAutomationElement, ui: IUIAutomation }
/// The page in this window. Asks another program, so not on a thread that anything waits for.
fn shown_in(window: isize) -> Option<Page> {
    if is_private_window(window) { return None }
    unsafe {
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
        if let Ok(ui) = ui.cast::<IUIAutomation2>() { let _ = (ui.SetConnectionTimeout(1500), ui.SetTransactionTimeout(2500)); }
        let is = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_DocumentControlTypeId.0)).ok()?;
        let was = name(&title(window));
        // A browser nobody asked before first has to get ready to answer. That can take seconds, in which somebody may
        // have gone to another page.
        for wait in [0u64, 250, 600, 1200, 2000, 3000] {
            std::thread::sleep(Duration::from_millis(wait));
            if wait > 600 && name(&title(window)) != was { return None }
            let Some(all) = ui.ElementFromHandle(HWND(window as *mut _)).and_then(|e| e.FindAll(TreeScope_Descendants, &is)).ok() else { continue };
            let (mut pages, mut docs) = (vec![], vec![]);
            for n in 0..all.Length().unwrap_or(0).min(60) {
                let Ok(e) = all.GetElement(n) else { continue };
                let Some(at) = e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).and_then(|v| v.CurrentValue()).ok() else { continue };
                let Ok(r) = e.CurrentBoundingRectangle() else { continue };
                pages.push((at.to_string(), r, e.CurrentHasKeyboardFocus().is_ok_and(|x| x.as_bool())));
                docs.push(e);
            }
            if let Some(n) = choose(&pages) { return Some(Page { address: crate::work::web_address(&pages[n].0)?, at: area(pages[n].1), doc: docs.swap_remove(n), ui }) }
        }
    }
    None
}
impl Page {
    /// The words and links of the part of the page that can be seen, asked for all at once.
    fn things(&self) -> Vec<Thing> {
        unsafe {
            let of = |id| self.ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(id));
            let look = || -> windows::core::Result<Vec<Thing>> {
                let what = self.ui.CreateAndCondition(&self.ui.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?, &self.ui.CreateOrCondition(&of(UIA_TextControlTypeId.0)?, &of(UIA_HyperlinkControlTypeId.0)?)?)?;
                let with = self.ui.CreateCacheRequest()?;
                for p in [UIA_NamePropertyId, UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId, UIA_ValueValuePropertyId] { with.AddProperty(p)? }
                let all = self.doc.FindAllBuildCache(TreeScope_Descendants, &what, &with)?;
                Ok((0..all.Length()?.min(6000)).filter_map(|n| {
                    let e = all.GetElement(n).ok()?;
                    let link = (e.CachedControlType().ok()? == UIA_HyperlinkControlTypeId).then(|| e.GetCachedPropertyValue(UIA_ValueValuePropertyId).map(|v| v.to_string()).unwrap_or_default());
                    let at = shared(area(e.CachedBoundingRectangle().ok()?), self.at);
                    Some(Thing { words: e.CachedName().map(|x| x.to_string()).unwrap_or_default(), link, at }).filter(|t| at[2] > at[0] && at[3] > at[1] && (t.link.is_some() || !t.words.trim().is_empty()))
                }).collect())
            };
            // The words come after the page itself, when a browser is asked for the first time.
            for wait in [0u64, 300, 700, 1200] {
                std::thread::sleep(Duration::from_millis(wait));
                if let Ok(v) = look() && v.iter().any(|t| t.link.is_none()) { return v }
            }
        }
        vec![]
    }
    /// Everything the page says, or nothing if it doesn't tell.
    fn whole(&self) -> String {
        unsafe { self.doc.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).and_then(|t| t.DocumentRange()).and_then(|r| r.GetText(2_000_000)).map(|x| x.to_string()).unwrap_or_default() }
    }
    /// How far the video of a YouTube page is, in seconds, and where its picture is.
    fn moment(&self) -> Option<(Area, u32)> {
        let u = url::Url::parse(&self.address).ok()?;
        if !(u.host_str()?.ends_with("youtube.com") && u.path() == "/watch") { return None }
        unsafe {
            let is = self.ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_SliderControlTypeId.0)).ok()?;
            let all = self.doc.FindAll(TreeScope_Descendants, &is).ok()?;
            // The line under the picture is the widest one there is; loudness has a short one.
            let (at, now) = (0..all.Length().ok()?.min(20)).filter_map(|n| {
                let e = all.GetElement(n).ok()?;
                let v = e.GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId).ok()?;
                Some((area(e.CurrentBoundingRectangle().ok()?), v.CurrentValue().ok()?))
            }).max_by_key(|x| x.0[2] - x.0[0])?;
            let wide = at[2] - at[0];
            (wide > 200).then_some(([at[0] - 16, at[3] - wide * 11 / 16, at[2] + 16, at[3] + 60], now.max(0.0) as u32))
        }
    }
}

/// The window as it is on the screen now, and where that is.
fn grab(window: isize) -> Option<(Dots, (i32, i32))> {
    use windows::Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::{GetSystemMetrics, GetWindowRect, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN}};
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(HWND(window as *mut _), &mut r).ok()?;
        // A screenshot may take in more than the window.
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let all = [x, y, x + GetSystemMetrics(SM_CXVIRTUALSCREEN), y + GetSystemMetrics(SM_CYVIRTUALSCREEN)];
        let a = shared(all, [r.left - 400, r.top - 400, r.right + 400, r.bottom + 400]);
        let (w, h) = (a[2] - a[0], a[3] - a[1]);
        if w < 8 || h < 8 { return None }
        let screen = GetDC(None);
        let (dc, map) = (CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, w, h));
        let was = SelectObject(dc, map);
        let copied = BitBlt(dc, 0, 0, w, h, screen, a[0], a[1], SRCCOPY).is_ok();
        SelectObject(dc, was);
        let mut data = vec![0u8; w as usize * h as usize * 4];
        let mut head = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let read = GetDIBits(dc, map, 0, h as u32, Some(data.as_mut_ptr().cast()), &mut head, DIB_RGB_COLORS);
        let _ = (DeleteObject(map), DeleteDC(dc), ReleaseDC(None, screen));
        (copied && read == h).then_some((Dots { w: w as usize, h: h as usize, data }, (a[0], a[1])))
    }
}
/// Where on the screen a picture was just taken.
fn taken_at(window: isize, picture: &str) -> Option<Area> {
    let mut data = image::open(picture).ok()?.into_rgba8();
    let (w, h) = data.dimensions();
    data.pixels_mut().for_each(|p| p.0.swap(0, 2));
    let pic = Dots { w: w as usize, h: h as usize, data: data.into_raw() };
    // The tool that took it is still going away.
    for wait in [0u64, 200, 450] {
        std::thread::sleep(Duration::from_millis(wait));
        let (screen, (x, y)) = grab(window)?;
        if let Some((a, b)) = crate::spot::find(&screen, &pic) { let (x, y) = (x + a as i32, y + b as i32); return Some([x, y, x + w as i32, y + h as i32]) }
    }
    // The page moved on, or the picture isn't as large as what it shows. It ends where the pointer let go.
    let mut p = windows::Win32::Foundation::POINT::default();
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p).ok()? };
    crate::paste::log_diag("[PAGE] The picture isn't on the screen as it is, so the pointer says where it was");
    Some([p.x - w as i32, p.y - h as i32, p.x, p.y])
}

/// A clip that came out of a browser's window. `page`: what the copy itself said.
pub struct Ask { pub window: isize, pub id: String, pub page: Option<String>, pub words: Option<String>, pub picture: Option<String> }
/// The page something is from and the address of the place on it.
pub fn place_of(a: &Ask) -> Option<(String, Option<String>)> {
    // First of all, while the page still is as it was.
    let taken = a.picture.as_deref().filter(|_| a.words.is_none()).and_then(|p| taken_at(a.window, p));
    let Some(page) = shown_in(a.window) else {
        return Some(crate::spot::address(a.page.as_deref()?, &[], "", &Shown::Words(a.words.as_deref()?), None)).filter(|_| !is_private_window(a.window));
    };
    // Another tab may be in front by now.
    let host = |x: &str| url::Url::parse(x).ok().and_then(|u| u.host_str().map(str::to_owned));
    let same = a.page.as_ref().is_none_or(|p| host(p) == host(&page.address));
    let address = a.page.clone().unwrap_or_else(|| page.address.clone());
    let shown = match (&a.words, taken) {
        (Some(w), _) => Shown::Words(w),
        (None, Some(t)) if { let s = shared(t, page.at); s[2] - s[0] > 4 && s[3] - s[1] > 4 } => Shown::Area(shared(t, page.at)),
        _ => return Some((address, None)),
    };
    if !same { return Some(crate::spot::address(&address, &[], "", &shown, None)) }
    Some(crate::spot::address(&address, &page.things(), &page.whole(), &shown, page.moment()))
}

static ASK: OnceLock<Mutex<Sender<Ask>>> = OnceLock::new();
/// Gets ready to look pages up, one after another.
pub fn start(db: Arc<DbState>, bus: Bus) {
    let (to, from) = channel::<Ask>();
    if ASK.set(Mutex::new(to)).is_err() { return }
    std::thread::spawn(move || {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        while let Ok(ask) = from.recv() {
            let Some((page, spot)) = place_of(&ask) else { continue };
            if db.came_from(&ask.id, &page, spot.as_deref()).is_ok() && let Ok(Some(c)) = db.get_entry_by_id(&ask.id) { bus.send(Event::Clip(c)) }
        }
    });
}
/// Finds out which page a clip is from, a moment later.
pub fn look_up(ask: Ask) { if let Some(x) = ASK.get() && let Ok(x) = x.lock() { x.send(ask).ok(); } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_page_and_not_a_frame_in_it() {
        let r = |w, h| RECT { left: 0, top: 0, right: w, bottom: h };
        let p = |a: &str, x, on| (a.to_owned(), x, on);
        assert_eq!(choose(&[p("https://ads.com/f", r(300, 200), false), p("https://x.com/1", r(1200, 800), false)]), Some(1));
        // Two pages side by side: the one being used.
        assert_eq!(choose(&[p("https://a.com/", r(700, 800), false), p("https://b.com/", r(600, 800), true)]), Some(1));
        assert_eq!(choose(&[p("https://a.com/", r(0, 0), true)]), None);
        assert_eq!(choose(&[]), None);
    }
    #[test]
    fn private_windows_stay_private() {
        for x in ["Bank - Google Chrome (Incognito)", "New tab and 1 more page - [InPrivate] - Microsoft​ Edge", "Mozilla Firefox Private Browsing", "Neuer Tab – Google Chrome (Inkognito)"] { assert!(is_private(x), "{x}") }
        assert_eq!(name("(3) Home / X"), name("(12) Home / X"));
        assert!(!is_private("Scary Files Vol. 18 - YouTube - Dia"));
        assert!(is_browser("Dia.exe") && is_browser("msedge.exe") && !is_browser("msedgewebview2.exe") && !is_browser("Orca.exe"));
    }
    /// For scripts/live14.py: PAGE_WINDOW is a real browser window. A clip of that moment gets its page, or none.
    #[test]
    #[ignore = "needs a browser window"]
    fn a_real_window_says_where_it_is() {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        // Real dots, as the app has them.
        unsafe { let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
        if std::env::var("PAGE_ALL").is_ok() { let p = shown_in(std::env::var("PAGE_WINDOW").unwrap().parse().unwrap()).unwrap(); println!("AT {:?}", p.at); for t in p.things() { println!("THING {t:?}") } }
        let (t, var) = (std::time::Instant::now(), |x: &str| std::env::var(x).ok());
        let got = place_of(&Ask { window: var("PAGE_WINDOW").unwrap().parse().unwrap(), id: String::new(), page: None, words: var("PAGE_WORDS"), picture: var("PAGE_PICTURE") });
        println!("PAGE {}", serde_json::json!({"taken": var("PAGE_PICTURE").and_then(|p| taken_at(var("PAGE_WINDOW").unwrap().parse().unwrap(), &p)), "page": got.as_ref().map(|x| &x.0), "spot": got.as_ref().and_then(|x| x.1.as_ref()), "ms": t.elapsed().as_millis() as u64}));
    }
}
