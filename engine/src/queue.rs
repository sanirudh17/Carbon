//! Paste queue: after each Ctrl+V anywhere, the next queued clip takes its place on the clipboard.
//! The keyboard hook exists only while something is queued.
use crate::{Bus, Event, db::{ClipItem, DbState}, paste, watcher};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU32, Ordering}};
use std::time::Duration;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, MSG, PostThreadMessageW,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_QUIT,
};

static QUEUE: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
/// Pieces of a clip that was split, which wait here and nowhere else: they never enter the history.
static PIECES: Mutex<Option<HashMap<String, ClipItem>>> = Mutex::new(None);
static OWNER: Mutex<Option<(Arc<DbState>, Bus)>> = Mutex::new(None);
static THREAD: AtomicU32 = AtomicU32::new(0);
/// Whether what was pasted moves to the top of the history, as the setting says.
pub static TO_TOP: AtomicBool = AtomicBool::new(false);

fn ids() -> std::sync::MutexGuard<'static, VecDeque<String>> { QUEUE.lock().unwrap_or_else(|e| e.into_inner()) }

pub fn start(db: Arc<DbState>, bus: Bus) { *OWNER.lock().unwrap_or_else(|e| e.into_inner()) = Some((db, bus)) }
pub fn list() -> Vec<String> { ids().iter().cloned().collect() }

/// Queues a clip once, or takes it out again. The first one goes straight to the clipboard.
pub fn toggle(id: &str) {
    let first = {
        let mut q = ids();
        if let Some(at) = q.iter().position(|x| x == id) { q.remove(at); at == 0 } else { q.push_back(id.into()); q.len() == 1 }
    };
    if first { stage() }
    sync_hook();
}
pub fn remove(id: &str) {
    let first = { let mut q = ids(); let first = q.front().is_some_and(|x| x == id); q.retain(|x| x != id); first };
    if first { stage() }
    sync_hook();
}
/// Queues clips after the ones already waiting.
pub fn add(list: &[String]) {
    let first = { let mut q = ids(); let empty = q.is_empty(); for id in list { if !q.contains(id) { q.push_back(id.clone()) } } empty && !q.is_empty() };
    if first { stage() }
    sync_hook();
}
/// A waiting clip became several: the others wait right behind it, and the clipboard has its new words.
pub fn became(id: &str, others: &[String]) {
    let first = { let mut q = ids(); let Some(at) = q.iter().position(|x| x == id) else { return }; for (n, x) in others.iter().enumerate() { q.insert(at + 1 + n, x.clone()) } at == 0 };
    if first { stage() }
}
/// Queues the pieces of a clip, in order, after what is waiting.
pub fn add_pieces(pieces: &[String]) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let mut list = Vec::new();
    {
        let (mut all, waiting) = (PIECES.lock().unwrap_or_else(|e| e.into_inner()), ids());
        let all = all.get_or_insert_default();
        all.retain(|id, _| waiting.contains(id));
        for p in pieces {
            let mut c = paste::build_text_clip_item(p);
            c.id = format!("piece-{}", NEXT.fetch_add(1, Ordering::Relaxed));
            list.push(c.id.clone());
            all.insert(c.id.clone(), c);
        }
    }
    add(&list);
}
/// A queued clip, whether it is one of the history or a piece.
pub fn clip(db: &DbState, id: &str) -> Option<ClipItem> {
    if id.starts_with("piece-") { return PIECES.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(id).cloned() }
    db.get_entry_by_id(id).ok().flatten()
}
/// Moves the clip at `from` to `to`. The clipboard follows whichever is first.
pub fn shift(from: usize, to: usize) {
    let first = { let mut q = ids(); if from == to || from >= q.len() || to >= q.len() { return } let Some(x) = q.remove(from) else { return }; q.insert(to, x); from == 0 || to == 0 };
    if first { stage() }
}
pub fn reverse() {
    let many = { let mut q = ids(); q.make_contiguous().reverse(); q.len() > 1 };
    if many { stage() }
}
pub fn clear() { ids().clear(); sync_hook() }

fn stage() {
    let Some(id) = ids().front().cloned() else { return };
    let owner = OWNER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let Some((db, _)) = owner else { return };
    if let Some(clip) = clip(&db, &id) && paste::write_item_to_clipboard(&clip, false).is_ok() { watcher::mark_paste(&clip) }
}
fn pasted() {
    // The app under the cursor reads the current clip first.
    std::thread::sleep(Duration::from_millis(75));
    let done = ids().pop_front();
    let app = paste::front_app();
    if let (Some(id), Some(app), Some((db, _))) = (&done, app, OWNER.lock().unwrap_or_else(|e| e.into_inner()).as_ref()) { db.pasted_into(id, &app).ok(); }
    if let Some(id) = done && TO_TOP.load(Ordering::SeqCst) && let Some((db, _)) = OWNER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() { db.bump_entry(&id).ok(); }
    stage();
    sync_hook();
    if let Some((_, bus)) = OWNER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() { bus.send(Event::Queue) }
}

fn sync_hook() {
    let (want, thread) = (!ids().is_empty(), THREAD.load(Ordering::SeqCst));
    if want && thread == 0 {
        std::thread::spawn(|| unsafe {
            if THREAD.compare_exchange(0, GetCurrentThreadId(), Ordering::SeqCst, Ordering::SeqCst).is_err() { return }
            let module = HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0);
            if let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), module, 0) {
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() { DispatchMessageW(&msg); }
                let _ = UnhookWindowsHookEx(hook);
            }
            THREAD.store(0, Ordering::SeqCst);
            // Something was added while this hook was on its way out.
            if !ids().is_empty() { sync_hook() }
        });
    } else if !want && thread != 0 {
        unsafe { let _ = PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)); }
    }
}
unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && w.0 as u32 == WM_KEYDOWN {
        let k = *(l.0 as *const KBDLLHOOKSTRUCT);
        let down = |vk: u16| GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000 != 0;
        // Carbon's own pastes are injected and do not count.
        if k.vkCode == 0x56 && !crate::system::simulated(&k) && down(VK_CONTROL.0) && !down(VK_SHIFT.0) && !down(VK_MENU.0) { std::thread::spawn(pasted); }
    }
    CallNextHookEx(HHOOK::default(), code, w, l)
}
