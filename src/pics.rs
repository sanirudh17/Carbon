//! App logos and pictures, decoded off the UI thread and shared by every window.
use crate::theme::Theme;
use rune::{El, Image, ImageCache, Pixels, SurfaceFit, Waker, el};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}};

macro_rules! logos { ($($n:literal),*) => { &[$(($n, include_bytes!(concat!("../assets/logos/", $n, "-dark.svg")) as &[u8], include_bytes!(concat!("../assets/logos/", $n, "-light.svg")) as &[u8])),*] } }
const LOGOS: &[(&str, &[u8], &[u8])] = logos!("vscode", "figma", "slack", "notion", "whatsapp", "outlook", "github", "chrome", "edge", "onepassword", "bitwarden", "keepass", "obs", "signal", "telegram");

/// Sides of the two copies kept of every picture: one for lists, one for previews.
const SMALL: u32 = 96;
const LARGE: u32 = 1600;
/// How many of each stay in memory: about 40 KB and 6 MB apiece.
const KEEP_SMALL: usize = 600;
const KEEP_LARGE: usize = 24;

type Key = (PathBuf, u32);
#[derive(Default)]
pub struct Pics {
    cache: Option<ImageCache>,
    apps: HashMap<(&'static str, bool), Image>,
    /// Pictures in memory, and when each was last drawn.
    files: RefCell<HashMap<Key, (Pixels, u64)>>,
    clock: Cell<u64>,
    /// Large ones let go while every window was closed, the last drawn first. They come back with the next window.
    let_go: RefCell<Vec<PathBuf>>,
    /// Large pictures that couldn't be opened, so that nobody waits for them twice.
    broken: RefCell<std::collections::HashSet<PathBuf>>,
    /// Which apps have an icon file of their own.
    icons: RefCell<HashMap<String, bool>>,
    work: Option<Arc<Work>>,
    web: Arc<Mutex<HashMap<String, Web>>>,
    /// Makes the windows draw themselves anew.
    pub redraw: Option<Waker>,
}
/// A picture of a copied page: on its way, here, or not to be had.
enum Web { Coming, Here(PathBuf, (u32, u32)), Gone }
/// Pictures waiting to be decoded. The one asked for last is wanted most, so it goes first.
#[derive(Default)]
struct Work {
    jobs: Mutex<Queue>,
    some: Condvar,
    /// Bumped whenever a decode finishes, fails, or finishes building mipmaps in Rune.
    done: (Mutex<u64>, Condvar),
}
#[derive(Default)]
struct Queue {
    pending: VecDeque<(PathBuf, u32, Pixels)>,
    /// Paths currently being decoded by a worker or `open_now`, so two threads never decode the same file twice.
    busy: HashSet<PathBuf>,
    failed: HashSet<(PathBuf, u32)>,
}
/// The longest a window waits for a picture it is about to show. Only a file that won't open takes this long.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);
impl Work {
    fn jobs(&self) -> std::sync::MutexGuard<'_, Queue> { self.jobs.lock().unwrap_or_else(|e| e.into_inner()) }
    fn signal_done(&self) {
        { let mut g = self.done.0.lock().unwrap_or_else(|e| e.into_inner()); *g = g.wrapping_add(1); }
        self.done.1.notify_all();
    }
    fn wait_done(&self, since: u64, start: std::time::Instant, stop: impl Fn() -> bool) {
        let mut g = self.done.0.lock().unwrap_or_else(|e| e.into_inner());
        while *g == since && !stop() {
            let Some(left) = PATIENCE.checked_sub(start.elapsed()) else { break };
            if left.is_zero() { break }
            g = self.done.1.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// Where copies are kept. They go when their picture goes: see `sweep`.
fn copies() -> PathBuf { carbon_engine::paths::data().join("small") }
fn media() -> PathBuf { carbon_engine::paths::data().join("media") }
fn copy_of(path: &Path, side: u32) -> Option<PathBuf> {
    if side != SMALL && side != LARGE || path.parent() != Some(&media()) { return None }
    Some(copies().join(format!("{}-{side}.png", path.file_name()?.to_str()?)))
}
fn open(path: &Path) -> Option<image::DynamicImage> { image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok() }
fn open_cached_png(path: &Path) -> Option<image::DynamicImage> {
    let bytes = std::fs::read(path).ok()?;
    image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()
}
fn save_raw(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    use image::ImageEncoder;
    let opaque = rgba.chunks_exact(4).all(|p| p[3] == 255);
    let mut out = Vec::new();
    let e = image::codecs::png::PngEncoder::new_with_quality(&mut out, image::codecs::png::CompressionType::Fast, image::codecs::png::FilterType::Sub);
    let ok = if opaque {
        let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
        for p in rgba.chunks_exact(4) { rgb.extend_from_slice(&p[..3]); }
        e.write_image(&rgb, w, h, image::ExtendedColorType::Rgb8).is_ok()
    } else {
        e.write_image(rgba, w, h, image::ExtendedColorType::Rgba8).is_ok()
    };
    if ok {
        static N: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(copies()).ok();
        let tmp = path.with_extension(format!("png.{}.{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        if std::fs::write(&tmp, out).is_ok() && std::fs::rename(&tmp, path).is_err() {
            std::fs::remove_file(&tmp).ok();
        }
    }
}
/// Decodes one or more sizes for `path` with at most one open of the original file, feeding each
/// `Pixels` handle before writing disk copies so the UI never waits on PNG encoding.
fn decode_batch(path: &Path, batch: &[(u32, Pixels)], cache: &ImageCache, bg_save: bool) -> Vec<(u32, bool)> {
    let mut results = Vec::with_capacity(batch.len());
    let mut missing = Vec::new();
    for (side, to) in batch {
        if let Some(img) = copy_of(path, *side).filter(|c| c.exists()).and_then(|c| open_cached_png(&c)) {
            let img = img.to_rgba8();
            cache.rgba_into(to, img.width(), img.height(), img.into_raw());
            results.push((*side, true));
        } else {
            missing.push((*side, to.clone()));
        }
    }
    if missing.is_empty() { return results }
    let Some(orig) = open(path) else {
        for (side, _) in missing { results.push((side, false)); }
        return results;
    };
    let max_dim = orig.width().max(orig.height());
    let fit = |side: u32| if max_dim > side { orig.thumbnail(side, side).to_rgba8() } else { orig.to_rgba8() };
    let mut had_small = false;
    let mut had_large = false;
    let mut to_save: Vec<(PathBuf, u32, u32, Arc<[u8]>)> = Vec::new();
    for (side, to) in missing {
        if side == SMALL { had_small = true }
        if side == LARGE { had_large = true }
        let img = fit(side);
        let (w, h) = (img.width(), img.height());
        let raw: Arc<[u8]> = img.into_raw().into();
        cache.rgba_into(&to, w, h, Arc::clone(&raw));
        if max_dim > side && let Some(c) = copy_of(path, side) { to_save.push((c, w, h, raw)); }
        results.push((side, true));
    }
    // The original is open anyway, so the preview's copy is made along with the list's.
    if had_small && !had_large && max_dim > LARGE && let Some(c) = copy_of(path, LARGE).filter(|c| !c.exists()) {
        let img = fit(LARGE);
        let (w, h) = (img.width(), img.height());
        to_save.push((c, w, h, img.into_raw().into()));
    }
    if !to_save.is_empty() {
        let write = move || { for (c, w, h, raw) in to_save { save_raw(&c, w, h, &raw); } };
        if bg_save { std::thread::spawn(write); } else { write(); }
    }
    results
}
/// Removes copies whose picture was deleted. Lists reload often, so several asks become one.
pub fn sweep() {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::SeqCst) { return }
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        BUSY.store(false, Ordering::SeqCst);
        let there: std::collections::HashSet<_> = std::fs::read_dir(media()).into_iter().flatten().flatten().filter_map(|f| f.file_name().into_string().ok()).collect();
        for f in std::fs::read_dir(copies()).into_iter().flatten().flatten() {
            let name = f.file_name().into_string().unwrap_or_default();
            if name.rsplit_once('-').is_none_or(|(of, _)| !there.contains(of)) { std::fs::remove_file(f.path()).ok(); }
        }
    });
}

impl Pics {
    pub fn start(&mut self, waker: Waker) {
        if self.cache.is_some() { return }
        let work = Arc::new(Work::default());
        let w = work.clone();
        let waker: Waker = Arc::new(move || { w.signal_done(); waker(); });
        for _ in 0..2 {
            let (work, waker) = (work.clone(), waker.clone());
            std::thread::spawn(move || {
                let cache = ImageCache::new(waker);
                loop {
                    let (path, batch) = {
                        let mut q = work.jobs();
                        loop {
                            if let Some(i) = q.pending.iter().rposition(|j| !q.busy.contains(&j.0)) {
                                let (path, side, to) = q.pending.remove(i).unwrap();
                                q.busy.insert(path.clone());
                                let mut batch = vec![(side, to)];
                                let mut n = q.pending.len();
                                while n > 0 {
                                    n -= 1;
                                    if q.pending[n].0 == path {
                                        let (_, s, p) = q.pending.remove(n).unwrap();
                                        batch.push((s, p));
                                    }
                                }
                                break (path, batch);
                            }
                            q = work.some.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    let outcomes = decode_batch(&path, &batch, &cache, false);
                    {
                        let mut q = work.jobs();
                        q.busy.remove(&path);
                        for (side, ok) in outcomes { if !ok { q.failed.insert((path.clone(), side)); } }
                        work.some.notify_all();
                    }
                    work.signal_done();
                }
            });
        }
        self.work = Some(work);
        let cache = ImageCache::new(waker);
        for (name, dark, light) in LOGOS {
            for (is_light, bytes) in [(false, *dark), (true, *light)] { self.apps.insert((name, is_light), cache.svg(bytes.to_vec(), 18.0, 2.0)); }
        }
        self.cache = Some(cache);
    }
    /// A picture inside a copied page and its size. `None` while it is being fetched, `Some(None)` when
    /// there is none to be had. Asking starts the fetching, so only pages somebody looks at do.
    pub fn web(&self, src: &str) -> Option<Option<(Pixels, (u32, u32))>> {
        let Some(waker) = &self.redraw else { return Some(None) };
        let mut web = self.web.lock().unwrap_or_else(|e| e.into_inner());
        match web.get(src) {
            Some(Web::Coming) => None,
            Some(Web::Gone) => Some(None),
            Some(Web::Here(p, size)) => { let (p, size) = (p.clone(), *size); drop(web); Some(Some((self.file(&p, LARGE, true), size))) }
            None => {
                web.insert(src.to_owned(), Web::Coming);
                let (src, web, waker) = (src.to_owned(), self.web.clone(), waker.clone());
                std::thread::spawn(move || {
                    static TURNS: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());
                    // A page can hold a hundred; four at a time.
                    { let mut n = TURNS.0.lock().unwrap_or_else(|e| e.into_inner()); while *n >= 4 { n = TURNS.1.wait(n).unwrap_or_else(|e| e.into_inner()) } *n += 1 }
                    let got = carbon_engine::rich::picture(&src);
                    *TURNS.0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
                    TURNS.1.notify_one();
                    web.lock().unwrap_or_else(|e| e.into_inner()).insert(src, got.map_or(Web::Gone, |(p, s)| Web::Here(p, s)));
                    waker();
                });
                None
            }
        }
    }
    pub fn load(&self, bytes: &'static [u8]) -> Option<Image> { self.cache.as_ref().map(|c| c.load(bytes.to_vec())) }
    /// A picture file no larger than `side` pixels. Empty until decoded; the window redraws then.
    /// `now` puts it before everything else waiting.
    fn file(&self, path: &Path, side: u32, now: bool) -> Pixels {
        let mut files = self.files.borrow_mut();
        let tick = self.clock.get() + 1;
        self.clock.set(tick);
        let key = (path.to_owned(), side);
        if let Some((p, seen)) = files.get_mut(&key) {
            *seen = tick;
            if now && p.size().0 == 0 && let Some(work) = &self.work {
                let mut q = work.jobs();
                if let Some(n) = q.pending.iter().position(|j| j.0 == path && j.1 == side) && let Some(j) = q.pending.remove(n) { q.pending.push_back(j) }
            }
            return p.clone();
        }
        let p = Pixels::new();
        // Nothing opens pictures yet, so this one isn't remembered: it is asked for again.
        let Some(work) = &self.work else { return p };
        let job = (path.to_owned(), side, p.clone());
        {
            let mut q = work.jobs();
            q.failed.remove(&(path.to_owned(), side));
            if now { q.pending.push_back(job) } else { q.pending.push_front(job) }
        }
        work.some.notify_one();
        files.insert(key, (p.clone(), tick));
        // The ones not drawn for longest make room.
        let big = side > SMALL;
        let keep = if big { KEEP_LARGE } else { KEEP_SMALL };
        let mut same: Vec<(u64, Key)> = files.iter().filter(|(k, _)| (k.1 > SMALL) == big).map(|(k, v)| (v.1, k.clone())).collect();
        if same.len() > keep { same.sort_unstable(); for (_, k) in same.iter().take(same.len() - keep * 3 / 4) { files.remove(k); } }
        p
    }
    /// For lists.
    pub fn small(&self, c: &crate::model::Clip) -> Option<Pixels> { c.picture.clone().or_else(|| c.file.as_ref().map(|f| self.file(f, SMALL, true))) }
    /// For previews: sharp from the first frame. One that wasn't opened ahead is opened here and now, before
    /// the frame that shows it is drawn, instead of the list's small copy standing in for a moment.
    pub fn large(&self, c: &crate::model::Clip) -> Option<Pixels> {
        if c.picture.is_some() { return c.picture.clone() }
        let f = c.file.as_ref()?;
        let p = self.file(f, LARGE, true);
        if p.size().0 == 0 && !self.open_now(f, &p) { return Some(self.file(f, SMALL, true)) }
        Some(p)
    }
    fn open_now(&self, path: &Path, p: &Pixels) -> bool {
        let (Some(work), Some(cache)) = (&self.work, &self.cache) else { return false };
        if self.broken.borrow().contains(path) { return false }
        let t = std::time::Instant::now();
        loop {
            if p.size().0 > 0 { return true }
            if t.elapsed() >= PATIENCE { break }
            let since = *work.done.0.lock().unwrap_or_else(|e| e.into_inner());
            let claim = {
                let mut q = work.jobs();
                if q.failed.contains(&(path.to_owned(), LARGE)) { None }
                else if !q.busy.contains(path) {
                    q.pending.retain(|j| !(j.0 == path && j.1 == LARGE));
                    q.busy.insert(path.to_owned());
                    Some(true)
                } else {
                    Some(false)
                }
            };
            match claim {
                None => break,
                Some(true) => {
                    let ok = decode_batch(path, &[(LARGE, p.clone())], cache, true).first().is_some_and(|x| x.1);
                    {
                        let mut q = work.jobs();
                        q.busy.remove(path);
                        if !ok { q.failed.insert((path.to_owned(), LARGE)); }
                        work.some.notify_all();
                    }
                    work.signal_done();
                    if !ok { break }
                    while p.size().0 == 0 && t.elapsed() < PATIENCE {
                        let s = *work.done.0.lock().unwrap_or_else(|e| e.into_inner());
                        work.wait_done(s, t, || p.size().0 > 0);
                    }
                    break;
                }
                Some(false) => work.wait_done(since, t, || p.size().0 > 0),
            }
        }
        let there = p.size().0 > 0;
        if !there { self.broken.borrow_mut().insert(path.to_owned()); }
        there
    }
    /// Every pixel, once it is open.
    pub fn whole(&self, c: &crate::model::Clip) -> Option<Pixels> { c.picture.clone().or_else(|| c.file.as_ref().map(|f| self.file(f, 8192, true))).filter(|p| p.size().0 > 0) }
    /// Opens a picture that may be looked at next.
    pub fn ahead(&self, c: &crate::model::Clip) { if c.picture.is_none() && let Some(f) = &c.file { self.file(f, LARGE, false); } }
    /// Opens the newest pictures before a window asks: at launch, and as each one is copied.
    pub fn warm(&self, clips: &[crate::model::Clip]) {
        for (n, c) in clips.iter().filter(|c| c.picture.is_none() && c.kind == crate::model::Kind::Image).take(12).enumerate() {
            let Some(f) = &c.file else { continue };
            self.file(f, SMALL, false);
            if n < 1 { self.file(f, LARGE, false); }
        }
    }
    /// Releases decoded large previews except `keep` once all windows are closed, while keeping
    /// list thumbnails and the images that can appear on the first frame of the next open.
    pub fn trim_large(&self, keep: &[PathBuf]) {
        // Pictures inside a copied page aren't waited for when they are drawn, so letting them go would show gaps.
        let mut keep = keep.to_vec();
        keep.extend(self.web.lock().unwrap_or_else(|e| e.into_inner()).values().filter_map(|w| if let Web::Here(p, _) = w { Some(p.clone()) } else { None }));
        let mut files = self.files.borrow_mut();
        let mut gone: Vec<(u64, PathBuf)> = files.iter().filter(|((path, side), _)| *side == LARGE && !keep.contains(path)).map(|((path, _), (_, seen))| (*seen, path.clone())).collect();
        gone.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        files.retain(|(path, side), _| *side <= SMALL || keep.iter().any(|k| k == path));
        let mut list = self.let_go.borrow_mut();
        let old = std::mem::take(&mut *list);
        list.extend(gone.into_iter().map(|x| x.1));
        for p in old { if !list.contains(&p) { list.push(p) } }
        list.truncate(KEEP_LARGE - 4);
        if let Some(work) = &self.work {
            work.jobs().pending.retain(|(path, side, _)| *side <= SMALL || keep.iter().any(|k| k == path));
        }
    }
    /// Opens what `trim_large` let go again, behind everything else that is waiting, so that a jump to any of
    /// them is as quick as if they had never left.
    pub fn bring_back(&self) {
        for p in std::mem::take(&mut *self.let_go.borrow_mut()) { if p.exists() { self.file(&p, LARGE, false); } }
    }
    /// Looks for icon files again; new ones arrive as apps are first copied from.
    pub fn forget(&self) { self.icons.borrow_mut().retain(|_, there| *there) }
    pub fn wait(&self) { for i in self.apps.values() { i.wait().ok(); } }

    /// The logo of the app a clip came from, by exe or display name.
    pub fn app(&self, app: &str, size: f32, k: &Theme) -> El {
        use crate::icons as i;
        let a = app.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| a.contains(w));
        let name = match () {
            _ if a.is_empty() => return el().size(size, size),
            _ if has(&["terminal", "powershell", "cmd.exe", "wezterm", "alacritty", "conhost"]) => return crate::ui::ic(&i::COMPUTER_TERMINAL01, size, k.text_2),
            _ if has(&["file explorer", "explorer.exe", "files"]) => return crate::ui::ic(&i::FOLDER01, size, k.text_2),
            _ if has(&["snip", "screenshot"]) => return crate::ui::ic(&i::SCISSOR, size, k.text_2),
            _ if has(&["visual studio code", "vscode", "code.exe"]) || a == "code" => "vscode",
            _ if has(&["1password"]) => "onepassword",
            _ if has(&["msedge", "microsoft edge"]) => "edge",
            _ => match LOGOS.iter().find(|l| a.contains(l.0)) {
                Some(l) => l.0,
                None => {
                    let file = carbon_engine::icons::file(&a);
                    if !*self.icons.borrow_mut().entry(a).or_insert_with(|| file.exists()) { return crate::ui::ic(&i::COMPUTER_ICON, size, k.text_3) }
                    return el().size(size, size).pixels_fit(&self.file(&file, 64, true), SurfaceFit::Fit);
                }
            },
        };
        match self.apps.get(&(name, k.look.light)) {
            Some(img) => el().size(size, size).pixels_fit(img.pixels(), SurfaceFit::Fit),
            None => el().size(size, size),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_png_preserves_opaque_and_transparent_pixels() {
        let dir = std::env::temp_dir().join(format!("carbon-pics-rgb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let opaque = image::RgbaImage::from_fn(32, 24, |x, y| image::Rgba([(x * 7) as u8, (y * 9) as u8, 180, 255]));
        let op_path = dir.join("op.png");
        save_raw(&op_path, opaque.width(), opaque.height(), opaque.as_raw());
        let dec = open(&op_path).unwrap();
        assert_eq!(dec.color(), image::ColorType::Rgb8, "opaque cache copy should be stored as RGB8");
        assert_eq!(dec.to_rgba8().as_raw(), opaque.as_raw());

        let trans = image::RgbaImage::from_fn(32, 24, |x, y| image::Rgba([40, 80, 120, if x == 5 && y == 3 { 128 } else { 255 }]));
        let tr_path = dir.join("tr.png");
        save_raw(&tr_path, trans.width(), trans.height(), trans.as_raw());
        let dec = open(&tr_path).unwrap();
        assert_eq!(dec.color(), image::ColorType::Rgba8, "translucent cache copy must preserve alpha");
        assert_eq!(dec.to_rgba8().as_raw(), trans.as_raw());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_file_fails_immediately_without_waiting_patience() {
        let mut p = Pics::default();
        p.start(Arc::new(|| {}));
        let mut c = crate::model::Clip::plain("gone");
        c.kind = crate::model::Kind::Image;
        c.file = Some(std::env::temp_dir().join("carbon-does-not-exist-999999.png"));
        let t = std::time::Instant::now();
        let px = p.large(&c).unwrap();
        assert_eq!(px.size(), (0, 0));
        assert!(t.elapsed() < std::time::Duration::from_millis(500), "missing file waited {:?}", t.elapsed());
    }

    #[test]
    fn trim_large_drops_old_previews_but_keeps_small_and_pinned_paths() {
        let dir = std::env::temp_dir().join(format!("carbon-pics-trim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let make = |n: u8| {
            let path = dir.join(format!("p{n}.png"));
            image::RgbaImage::from_pixel(64, 48, image::Rgba([n * 40, 80, 160, 255])).save(&path).unwrap();
            let mut c = crate::model::Clip::plain(&format!("p{n}"));
            c.kind = crate::model::Kind::Image;
            c.file = Some(path);
            c
        };
        let clips: Vec<_> = (0..5).map(make).collect();
        let mut p = Pics::default();
        p.start(Arc::new(|| {}));
        for c in &clips {
            p.small(c);
            assert_eq!(p.large(c).unwrap().size(), (64, 48));
        }
        let keep = vec![clips[0].file.clone().unwrap(), clips[1].file.clone().unwrap()];
        p.trim_large(&keep);
        let files = p.files.borrow();
        // All 5 SMALL thumbnails remain cached.
        for c in &clips { assert!(files.contains_key(&(c.file.clone().unwrap(), SMALL)), "SMALL must stay"); }
        // Only the 2 kept LARGE previews remain cached; the other 3 were released.
        for (i, c) in clips.iter().enumerate() {
            assert_eq!(files.contains_key(&(c.file.clone().unwrap(), LARGE)), i < 2, "clip {i} LARGE");
        }
        drop(files);
        // The next window brings the others back by itself.
        p.bring_back();
        let t = std::time::Instant::now();
        let there = || clips.iter().all(|c| p.files.borrow().get(&(c.file.clone().unwrap(), LARGE)).is_some_and(|x| x.0.size() == (64, 48)));
        while !there() && t.elapsed().as_secs() < 5 { std::thread::sleep(std::time::Duration::from_millis(5)) }
        assert!(there(), "trimmed previews come back once a window opens");
        // Re-requesting a trimmed picture still returns sharp full-resolution pixels immediately.
        assert_eq!(p.large(&clips[4]).unwrap().size(), (64, 48));
        std::fs::remove_dir_all(&dir).ok();
    }
}
