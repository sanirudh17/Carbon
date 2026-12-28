//! Windows' own notifications, for clips whose time has come. Carbon runs in the tray, so what is pressed on one comes
//! straight back to it; those of an earlier run lead nowhere and are taken away at the start.
use std::{collections::HashMap, path::PathBuf, sync::{LazyLock, Mutex}};
use windows::{Data::Xml::Dom::XmlDocument, Foundation::TypedEventHandler, UI::Notifications::{NotificationSetting, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager},
    Win32::System::{Com::{COINIT_MULTITHREADED, CoInitializeEx}, Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW}}, core::{HSTRING, IInspectable, Interface}};

/// One notification. `tag` takes the place of an earlier one with the same; a button is its name and what it answers.
pub struct Toast { pub tag: String, pub title: String, pub body: String, pub picture: Option<PathBuf>, pub press: String, pub buttons: Vec<(&'static str, String)> }

/// Those on show or in the notification center. Let go of, they would no longer say what was pressed.
static KEPT: LazyLock<Mutex<HashMap<String, ToastNotification>>> = LazyLock::new(Default::default);
const GROUP: &str = "reminders";

fn id() -> String { if cfg!(test) { "com.carbon.rune-test".into() } else if crate::paths::is_release() { "com.carbon.clipboard".into() } else { "com.carbon.rune-dev".into() } }
/// Tests write what would be shown into a file.
fn quiet() -> Option<PathBuf> { (cfg!(debug_assertions) && std::env::var_os("CARBON_QUIET").is_some()).then(|| crate::paths::data().join("toasts.txt")) }

fn safe(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).map(|c| match c { '&' => "&amp;".into(), '<' => "&lt;".into(), '>' => "&gt;".into(), '"' => "&quot;".into(), '\'' => "&apos;".into(), c => c.to_string() }).collect()
}
fn link(p: &std::path::Path) -> String { format!("file:///{}", p.to_string_lossy().replace('\\', "/").replace('%', "%25").replace(' ', "%20").replace('#', "%23")) }
/// It stays until it is answered, as reminders do.
fn xml(t: &Toast) -> String {
    let art = t.picture.as_ref().map_or_else(String::new, |p| format!("<image placement=\"appLogoOverride\" src=\"{}\"/>", safe(&link(p))));
    let buttons: String = t.buttons.iter().map(|(name, says)| format!("<action content=\"{}\" arguments=\"{}\"/>", safe(name), safe(says))).collect();
    format!("<toast scenario=\"reminder\" launch=\"{}\"><visual><binding template=\"ToastGeneric\"><text hint-maxLines=\"2\">{}</text><text>{}</text>{art}</binding></visual><actions>{buttons}</actions><audio src=\"ms-winsoundevent:Notification.Reminder\"/></toast>", safe(&t.press), safe(&t.title), safe(&t.body))
}

/// Windows shows notifications only for apps it knows by name.
fn known() -> Result<(), String> {
    // SAFETY: the strings outlive the calls.
    unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
    let icon = crate::paths::data().join("icon.png");
    if !icon.exists() { std::fs::write(&icon, include_bytes!("../../assets/icon.png")).ok(); }
    let key = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{}", id()));
    let set = |name: &str, v: &str| {
        let w: Vec<u16> = v.encode_utf16().chain([0]).collect();
        // SAFETY: `w` is as long as said and ends with a zero.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &HSTRING::from(name), REG_SZ.0, Some(w.as_ptr().cast()), (w.len() * 2) as u32) }.ok().map_err(|e| e.to_string())
    };
    set("DisplayName", if crate::paths::is_release() { "Carbon" } else { "Carbon Dev" })?;
    set("IconUri", &icon.to_string_lossy())
}

/// Whether Windows lets Carbon show notifications. Until it showed one Windows has no opinion, which is a yes.
pub fn allowed() -> bool {
    if quiet().is_some() { return true }
    known().ok();
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id())).and_then(|n| n.Setting()).map_or(true, |s| s == NotificationSetting::Enabled)
}

pub fn show(t: &Toast, silent: bool, answer: impl Fn(String) + Send + Sync + 'static) -> Result<(), String> {
    if let Some(file) = quiet() {
        use std::io::Write;
        // What a test puts into the file beside it counts as pressed.
        let (says, tag) = (file.with_file_name("press.txt"), t.tag.clone());
        std::thread::spawn(move || for _ in 0..1200 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let Ok(x) = std::fs::read_to_string(&says) else { continue };
            if x.split_once('\t').is_some_and(|x| x.0 == tag) { std::fs::remove_file(&says).ok(); return answer(x.split_once('\t').map_or(String::new(), |x| x.1.trim().to_owned())) }
        });
        return std::fs::OpenOptions::new().create(true).append(true).open(file).and_then(|mut f| writeln!(f, "{}\t{}", t.tag, xml(t).replace('\n', " "))).map_err(|e| e.to_string());
    }
    known()?;
    let go = || -> windows::core::Result<()> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml(t)))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        toast.SetTag(&HSTRING::from(&t.tag))?;
        toast.SetGroup(&HSTRING::from(GROUP))?;
        if silent { toast.SetSuppressPopup(true)? }
        toast.Activated(&TypedEventHandler::new(move |_: &Option<ToastNotification>, args: &Option<IInspectable>| {
            if let Some(a) = args.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok()) { answer(a.Arguments()?.to_string()) }
            Ok(())
        }))?;
        let by = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id()))?;
        by.Show(&toast)?;
        KEPT.lock().unwrap_or_else(|e| e.into_inner()).insert(t.tag.clone(), toast);
        Ok(())
    };
    go().map_err(|e| e.message())
}
/// Takes away those nobody needs any more.
pub fn keep(still: impl Fn(&str) -> bool) {
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let gone: Vec<String> = kept.keys().filter(|t| !still(t)).cloned().collect();
    if gone.is_empty() { return }
    let all = ToastNotificationManager::History();
    for tag in gone {
        kept.remove(&tag);
        if let Ok(h) = &all { h.RemoveGroupedTagWithId(&HSTRING::from(&tag), &HSTRING::from(GROUP), &HSTRING::from(id())).ok(); }
    }
}
/// Takes away all of them: at the start, those of the last run, and at the end.
pub fn clear() {
    KEPT.lock().unwrap_or_else(|e| e.into_inner()).clear();
    if quiet().is_none() && let Ok(h) = ToastNotificationManager::History() { h.ClearWithId(&HSTRING::from(id())).ok(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn toast(title: &str) -> Toast { Toast { tag: "t1".into(), title: title.into(), body: "Was due at 10:00 AM".into(), picture: Some("C:\\a b\\50%#1.png".into()), press: "open:t1".into(), buttons: vec![("Open", "open:t1".into()), ("In an hour", "hour:t1".into())] } }
    #[test]
    fn whatever_a_clip_says_stays_text() {
        let x = xml(&toast("<b> & \"q\" \u{0} 'é' 😀"));
        assert!(x.contains("&lt;b&gt; &amp; &quot;q&quot;  &apos;é&apos; 😀") && x.contains("file:///C:/a%20b/50%25%231.png"), "{x}");
        XmlDocument::new().unwrap().LoadXml(&HSTRING::from(x)).unwrap();
    }
    /// Windows really takes one. It goes to the notification center without a pop-up or a sound, and is taken away again.
    #[test]
    fn windows_takes_a_notification() {
        use windows::Win32::System::Registry::RegDeleteTreeW;
        std::fs::create_dir_all(crate::paths::data()).ok();
        let there = || ToastNotificationManager::History().unwrap().GetHistoryWithId(&HSTRING::from(id())).map_or(0, |v| v.Size().unwrap());
        let shown = show(&toast("A quiet test"), true, |_| {});
        let mut n = 0;
        for _ in 0..40 { n = there(); if n > 0 { break } std::thread::sleep(std::time::Duration::from_millis(50)) }
        keep(|_| false);
        let mut left = 1;
        for _ in 0..40 { left = there(); if left == 0 { break } std::thread::sleep(std::time::Duration::from_millis(50)) }
        // SAFETY: only the test's own name.
        unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{}", id()))); }
        shown.unwrap();
        assert_eq!((n, left), (1, 0));
    }
}
