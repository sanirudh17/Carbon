//! The very place on a page something was copied from: the post it is in, the words it shows, or the moment of a
//! video. A screenshot doesn't say where it was taken, so it is looked for in the window it was taken of, dot by dot.

/// Left, top, right, bottom on the screen.
pub type Area = [i32; 4];
/// Something on a page: its words, and where it leads if it is a link.
#[derive(Clone, Debug, Default)]
pub struct Thing { pub words: String, pub link: Option<String>, pub at: Area }
/// What a clip shows of the page.
pub enum Shown<'a> { Area(Area), Words(&'a str) }

fn mid(a: Area) -> (i32, i32) { (i32::midpoint(a[0], a[2]), i32::midpoint(a[1], a[3])) }
fn size(a: Area) -> i64 { i64::from((a[2] - a[0]).max(0)) * i64::from((a[3] - a[1]).max(0)) }
pub fn shared(a: Area, b: Area) -> Area { [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])] }
fn holds(a: Area, (x, y): (i32, i32)) -> bool { x >= a[0] && x < a[2] && y >= a[1] && y < a[3] }
fn plain(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase() }

/// The address of one post, comment or video, if that is what a link leads to, without what doesn't matter to it.
pub fn post(link: &str) -> Option<String> {
    let mut u = url::Url::parse(link).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())?;
    // A comment in a thread.
    if u.fragment().is_some_and(|f| ["issuecomment-", "discussion_r", "discussioncomment-", "comment-", "comment", "answer-", "pullrequestreview-"].iter().any(|x| f.strip_prefix(x).is_some_and(|n| n.len() > 2 && n.bytes().all(|b| b.is_ascii_digit())))) { return Some(u.into()) }
    let path: Vec<String> = u.path_segments()?.filter(|s| !s.is_empty()).map(str::to_owned).collect();
    let p: Vec<&str> = path.iter().map(String::as_str).collect();
    let digits = |x: &str| x.len() > 3 && x.bytes().all(|b| b.is_ascii_digit());
    let query = |name: &str| u.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
    // How much of the path names it.
    let keep = match p.as_slice() {
        ["watch"] => {
            let (v, comment) = (query("v")?, query("lc"));
            u.set_fragment(None);
            u.query_pairs_mut().clear().append_pair("v", &v).extend_pairs(comment.map(|c| ("lc", c)));
            return Some(u.into());
        }
        ["item"] if u.host_str() == Some("news.ycombinator.com") => { let id = query("id")?; u.set_fragment(None); u.query_pairs_mut().clear().append_pair("id", &id); return Some(u.into()) }
        [_, "status", id, ..] if digits(id) => 3,
        ["i", "web", "status", id, ..] if digits(id) => 4,
        ["r", _, "comments", _, _, comment, ..] if comment.len() > 3 => 6,
        ["r", _, "comments", _, _, ..] => 5,
        ["r", _, "comments", _] => 4,
        ["profile", _, "post", _, ..] => 4,
        ["feed", "update", _, ..] => 3,
        ["shorts" | "p" | "reel", _, ..] => 2,
        ["a", id, ..] if digits(id) => 2,
        [who, "post" | "video", _, ..] if who.starts_with('@') => 3,
        [_, "p" | "reel" | "posts", id, ..] if id.len() > 3 => 3,
        [who, id] if who.starts_with('@') && digits(id) => 2,
        _ => return None,
    };
    let path = p[..keep].join("/");
    u.set_path(&path);
    (u.set_query(None), u.set_fragment(None));
    Some(u.into())
}

/// Which post of the page's an area belongs to. A post's own link is on it or above it, at its name and time.
fn post_at(page: &str, things: &[Thing], area: Area) -> Option<String> {
    let host = |x: &str| url::Url::parse(x).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_owned()));
    let home = host(page);
    let links: Vec<(String, Area)> = things.iter().filter(|t| size(t.at) > 0).filter_map(|t| Some((post(t.link.as_deref()?)?, t.at))).filter(|(l, _)| host(l) == home).collect();
    let (_, y) = mid(area);
    // On a post's own page others stand in a column beside it.
    let far = if post(page).is_some() { 0 } else { 250 };
    let near = |a: &Area| a[0] < area[2] + far && a[2] > area[0] - far;
    // On a picture that is a link of its own.
    if let Some(x) = links.iter().filter(|l| size(shared(l.1, area)) * 2 > size(area) || holds(l.1, mid(area)) && (l.1[3] - l.1[1]) * 2 > area[3] - area[1]).min_by_key(|l| size(l.1)) { return Some(x.0.clone()) }
    let above = links.iter().filter(|l| near(&l.1) && mid(l.1).1 <= area[1]).max_by_key(|l| mid(l.1).1);
    let inside = links.iter().filter(|l| near(&l.1) && mid(l.1).1 > area[1] && mid(l.1).1 < area[3]).min_by_key(|l| mid(l.1).1);
    match (above, inside) {
        // The picture begins in one post and goes on into the next: the one there is more of.
        (Some(a), Some(b)) => Some(if mid(b.1).1 > y { a } else { b }.0.clone()),
        (Some(x), None) | (None, Some(x)) => Some(x.0.clone()),
        // A post scrolled so far that its name is gone still has its buttons below.
        (None, None) if post(page).is_none() => links.iter().filter(|l| near(&l.1) && mid(l.1).1 >= area[3]).min_by_key(|l| mid(l.1).1).map(|l| l.0.clone()),
        _ => None,
    }
}

fn coded(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect() }
/// What makes a browser go to these words and mark them. Long ones by how they begin and end. `whole` is all that the
/// page says, if that is known: a beginning that is there more than once goes on until it isn't, or leads nowhere.
fn mark(first: &str, last: &str, whole: &str) -> Option<String> {
    let (a, b): (Vec<_>, Vec<_>) = (first.split_whitespace().collect(), last.split_whitespace().collect());
    let one = first == last;
    if a.is_empty() || b.is_empty() || one && a.len() < 3 && first.chars().filter(|c| c.is_alphanumeric()).count() < 14 { return None }
    let times = |x: &str| if whole.is_empty() { 1 } else { whole.matches(&x.to_lowercase()).take(2).count() };
    if one && a.len() <= 9 { return (times(&a.join(" ")) < 2).then(|| coded(&a.join(" "))) }
    let n = (a.len().min(5)..=a.len().min(40)).find(|n| times(&a[..*n].join(" ")) < 2)?;
    // How it ends may be there before, but only what comes after the beginning counts.
    let end = &b[b.len().saturating_sub(5).max(if one { n } else { 0 })..];
    let start = coded(&a[..n].join(" "));
    let m = if end.is_empty() { start } else { format!("{start},{}", coded(&end.join(" "))) };
    (m.len() <= 900).then_some(m)
}
fn marked(page: &str, mark: &str) -> String {
    let page = page.split(":~:").next().unwrap_or(page);
    format!("{page}{}:~:text={mark}", if page.contains('#') { "" } else { "#" })
}
/// Words that say where on a page this is, and will still be there next time: not a number, a time or a button.
fn telling(s: &str) -> usize { let n = s.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).count(); if s.chars().filter(|c| c.is_alphabetic()).count() * 10 < s.chars().filter(|c| !c.is_whitespace()).count() * 6 { 0 } else { n } }

/// The page as it should be kept, and the address that leads to the place itself. `moment` is how far a video on it is.
pub fn address(page: &str, things: &[Thing], whole: &str, shown: &Shown, moment: Option<(Area, u32)>) -> (String, Option<String>) {
    let whole = plain(whole);
    let words: Vec<&Thing> = things.iter().filter(|t| t.link.is_none()).collect();
    let area = match shown {
        Shown::Area(a) => Some(*a),
        Shown::Words(w) => {
            let w = plain(w);
            let part = |t: &&&Thing| { let x = plain(&t.words); x.chars().count() >= 6 && (w.contains(&x) || x.contains(&w) && !w.is_empty()) };
            words.iter().filter(part).map(|t| t.at).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
        }
    };
    let own = area.and_then(|a| post_at(page, things, a)).filter(|x| post(page).as_ref() != Some(x));
    if let (None, Some(a), Some((player, at)), Shown::Area(_)) = (&own, area, moment, shown) && at > 0 && size(shared(player, a)) * 2 > size(a) && let Ok(mut u) = url::Url::parse(page) {
        let rest: Vec<(String, String)> = u.query_pairs().filter(|(k, _)| k != "t" && k != "start").map(|(a, b)| (a.into_owned(), b.into_owned())).collect();
        u.query_pairs_mut().clear().extend_pairs(rest).append_pair("t", &format!("{at}s"));
        return (page.to_owned(), Some(u.into()));
    }
    let base = own.clone().unwrap_or_else(|| page.to_owned());
    let found = match (shown, area) {
        (Shown::Words(w), _) => {
            let lines: Vec<&str> = w.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            // A word or two may be anywhere on the page. What stands around them isn't.
            lines.first().zip(lines.last()).filter(|_| url::Url::parse(w.trim()).is_err()).and_then(|(a, b)| mark(a, b, &whole).or_else(|| {
                let w = plain(w);
                let mut around = words.iter().filter(|t| plain(&t.words).contains(&w));
                around.next().filter(|_| around.next().is_none()).and_then(|t| mark(t.words.trim(), t.words.trim(), &whole))
            }))
        }
        (_, Some(a)) => {
            let twice = |t: &Thing| words.iter().filter(|x| x.words == t.words).count() > 1;
            let within = |t: &&&Thing| holds(a, mid(t.at)) || size(shared(t.at, a)) * 10 > size(t.at) * 6 || size(shared(t.at, a)) * 2 > size(a);
            let good = |t: &&&Thing| telling(&t.words) >= 3 && !twice(t);
            // Words of the next post aren't on this one's page.
            let same = |t: &&&Thing| own.is_none() || post_at(page, things, t.at) == own;
            let mut v: Vec<_> = words.iter().filter(within).filter(good).filter(same).collect();
            v.sort_by_key(|t| (t.at[1], t.at[0]));
            let pick = v.iter().find(|t| telling(&t.words) >= 6).or_else(|| v.iter().max_by_key(|t| telling(&t.words))).copied()
                // Nothing to read in it: what stands closest. In a feed that may be somebody else's post.
                .or_else(|| if own.is_some() { None } else {
                    let far = |t: &&&Thing| (a[1] - t.at[3]).max(t.at[1] - a[3]).max(0);
                    words.iter().filter(good).filter(|t| t.at[0] < a[2] && t.at[2] > a[0] && far(t) < 500).min_by_key(far)
                });
            pick.into_iter().chain(v.iter().copied()).find_map(|t| mark(t.words.trim(), t.words.trim(), &whole))
        }
        _ => None,
    };
    let exact = found.map(|m| marked(&base, &m)).or_else(|| own.clone());
    (base, exact)
}

// ---- Finding a picture on the screen ----

/// A picture as the screen has it: four bytes for each dot, blue first.
pub struct Dots { pub w: usize, pub h: usize, pub data: Vec<u8> }
impl Dots {
    fn at(&self, x: usize, y: usize) -> [u8; 3] { let n = (y * self.w + x) * 4; [self.data[n], self.data[n + 1], self.data[n + 2]] }
}
fn apart(a: [u8; 3], b: [u8; 3]) -> i32 { (0..3).map(|n| (i32::from(a[n]) - i32::from(b[n])).abs()).max().unwrap_or(0) }

/// Where in `screen` the picture is, dot for dot. Some of its sharpest edges are enough to know it: both sides of
/// each, as one side is often the ground, which is everywhere.
pub fn find(screen: &Dots, pic: &Dots) -> Option<(usize, usize)> {
    if pic.w < 8 || pic.h < 8 || pic.w > screen.w || pic.h > screen.h { return None }
    // The sharpest edge in each field of a grid over it. Its rim is left out: some tools draw a line there.
    let (cols, rows) = (12.min(pic.w / 6).max(1), 8.min(pic.h / 6).max(1));
    let mut probes = vec![];
    for r in 0..rows { for c in 0..cols {
        let (x0, x1, y0, y1) = (3 + c * (pic.w - 7) / cols, 3 + (c + 1) * (pic.w - 7) / cols, 3 + r * (pic.h - 7) / rows, 3 + (r + 1) * (pic.h - 7) / rows);
        let step = ((x1 - x0) * (y1 - y0) / 900 + 1).min(5);
        let mut best = (0, (0, 0), (0, 0));
        for y in (y0..y1).step_by(step) { for x in x0..x1 { for next in [(x + 1, y), (x, y + 1)] { let d = apart(pic.at(x, y), pic.at(next.0, next.1)); if d > best.0 { best = (d, (x, y), next) } } } }
        if best.0 >= 24 { probes.push(best) }
    } }
    if probes.len() < 4 { return None }
    probes.sort_by_key(|p| std::cmp::Reverse(p.0));
    // What moved meanwhile, a caret or an advert, may differ.
    let most = probes.len() / 6;
    let ground = pic.at(3, 3);
    let probes: Vec<_> = probes.into_iter().map(|(_, a, b)| {
        // The side that isn't the ground first: it says no sooner.
        let (a, b) = if apart(pic.at(a.0, a.1), ground) < apart(pic.at(b.0, b.1), ground) { (b, a) } else { (a, b) };
        (a, pic.at(a.0, a.1), b, pic.at(b.0, b.1))
    }).collect();
    let mut found = None;
    for y in 0..=screen.h - pic.h { for x in 0..=screen.w - pic.w {
        let mut wrong = 0;
        for (a, one, b, two) in &probes { if apart(screen.at(x + a.0, y + a.1), *one) > 14 || apart(screen.at(x + b.0, y + b.1), *two) > 14 { wrong += 1; if wrong > most { break } } }
        if wrong > most { continue }
        // Twice the same thing on the screen says nothing.
        if found.is_some_and(|(a, b): (usize, usize)| a.abs_diff(x) > 2 || b.abs_diff(y) > 2) { return None }
        found = found.or(Some((x, y)));
    } }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    fn words(s: &str, at: Area) -> Thing { Thing { words: s.into(), link: None, at } }
    fn link(s: &str, at: Area) -> Thing { Thing { words: "3h".into(), link: Some(s.into()), at } }

    #[test]
    fn knows_a_post_by_its_address() {
        for (a, b) in [
            ("https://x.com/maya/status/1871234567890/photo/1", "https://x.com/maya/status/1871234567890"),
            ("https://x.com/maya/status/1871234567890/analytics", "https://x.com/maya/status/1871234567890"),
            ("https://www.reddit.com/r/rust/comments/1abcd/a_title/?share=1", "https://www.reddit.com/r/rust/comments/1abcd/a_title"),
            ("https://www.reddit.com/r/rust/comments/1abcd/a_title/kx12ab/", "https://www.reddit.com/r/rust/comments/1abcd/a_title/kx12ab"),
            ("https://www.youtube.com/watch?v=abc&t=4s&list=x", "https://www.youtube.com/watch?v=abc"),
            ("https://news.ycombinator.com/item?id=42", "https://news.ycombinator.com/item?id=42"),
            ("https://github.com/a/b/issues/3#issuecomment-12345", "https://github.com/a/b/issues/3#issuecomment-12345"),
            ("https://bsky.app/profile/maya.dev/post/3kabc", "https://bsky.app/profile/maya.dev/post/3kabc"),
            ("https://www.instagram.com/p/Cabc/", "https://www.instagram.com/p/Cabc"),
        ] { assert_eq!(post(a).as_deref(), Some(b)) }
        for a in ["https://x.com/maya", "https://x.com/home", "https://github.com/a/b/issues/3", "https://example.com/a", "javascript:void(0)", "https://github.com/a/b#comments"] { assert_eq!(post(a), None, "{a}") }
    }
    #[test]
    fn a_feed_leads_to_the_post() {
        let t = [
            link("https://x.com/a/status/11111", [300, 100, 340, 120]), words("The first post has these words in it", [220, 130, 700, 170]), link("https://x.com/a/status/11111/analytics", [600, 300, 640, 320]),
            link("https://x.com/b/status/22222", [300, 400, 340, 420]), words("Another post which says something else today", [220, 430, 700, 470]), link("https://x.com/b/status/22222/photo/1", [220, 480, 700, 800]),
            link("https://x.com/b/status/22222/analytics", [600, 820, 640, 840]), words("Trends for you are over here now", [900, 100, 1100, 130]),
        ];
        let go = |a| address("https://x.com/home", &t, "", &Shown::Area(a), None);
        assert_eq!(go([210, 90, 710, 200]), ("https://x.com/a/status/11111".into(), Some("https://x.com/a/status/11111#:~:text=The%20first%20post%20has%20these%20words%20in%20it".into())));
        // Only the picture of the second one.
        assert_eq!(go([240, 500, 660, 780]), ("https://x.com/b/status/22222".into(), Some("https://x.com/b/status/22222".into())));
        // Mostly the first, and a little of the second.
        assert_eq!(go([210, 125, 710, 440]).0, "https://x.com/a/status/11111");
        // The name scrolled away: its own buttons are below.
        assert_eq!(address("https://x.com/home", &t[2..], "", &Shown::Area([220, 200, 700, 290]), None).0, "https://x.com/a/status/11111");
        // Words that were copied.
        assert_eq!(address("https://x.com/home", &t, "", &Shown::Words("Another post which says"), None), ("https://x.com/b/status/22222".into(), Some("https://x.com/b/status/22222#:~:text=Another%20post%20which%20says".into())));
        // The words of the next one don't belong to it.
        assert_eq!(go([210, 350, 710, 475]).1.unwrap(), "https://x.com/b/status/22222#:~:text=Another%20post%20which%20says%20something%20else%20today");
        assert_eq!(go([210, 210, 710, 460]).1.unwrap(), "https://x.com/a/status/11111");
        // The post is open already.
        assert_eq!(address("https://x.com/a/status/11111", &t[..3], "", &Shown::Area([210, 90, 710, 200]), None).0, "https://x.com/a/status/11111");
    }
    #[test]
    fn an_article_opens_at_the_words() {
        let page = "https://example.com/story?x=1#top";
        let t = [words("Menu", [0, 0, 60, 20]), words("Share this story with your friends", [0, 40, 300, 60]), words("Share this story with your friends", [0, 900, 300, 920]),
            words("The harbour was quiet, well-lit & cold when the last of the boats came in that evening.", [100, 200, 700, 260]), words("12:04 98% 1,204", [100, 270, 200, 290])];
        let at = |a| address(page, &t, "", &Shown::Area(a), None).1;
        assert_eq!(at([90, 190, 710, 300]).unwrap(), "https://example.com/story?x=1#top:~:text=The%20harbour%20was%20quiet%2C%20well%2Dlit,boats%20came%20in%20that%20evening.");
        assert_eq!(at([100, 300, 700, 600]), at([90, 190, 710, 300]), "a picture without words: what stands beside it");
        assert_eq!(address(page, &t[..3], "", &Shown::Area([0, 30, 300, 70]), None).1, None, "what is there twice leads nowhere");
        assert!(address(page, &[], "", &Shown::Words("First line of it here\n\nand the very last one of them all"), None).1.unwrap().ends_with("#top:~:text=First%20line%20of%20it%20here,last%20one%20of%20them%20all"));
        assert_eq!(address(page, &t, "", &Shown::Words("quiet"), None).1, at([90, 190, 710, 300]), "one word: the sentence around it");
        assert_eq!(address(page, &[], "", &Shown::Words("quiet"), None), (page.into(), None));
        // Begun the same way twice: more of it, until it is only there once.
        let all = "Seven gulls stood on the roof in spring. Seven gulls stood on the roof in autumn, and argued about bread all day long.";
        let to = |w| address(page, &[], all, &Shown::Words(w), None).1;
        assert!(to("Seven gulls stood on the roof in autumn, and argued about bread all day long.").unwrap().ends_with("text=Seven%20gulls%20stood%20on%20the%20roof%20in%20autumn%2C,about%20bread%20all%20day%20long."));
        assert_eq!(to("Seven gulls stood on"), None);
        assert_eq!(address(page, &[], "", &Shown::Words("https://example.com/other"), None).1, None);
    }
    #[test]
    fn a_video_opens_at_the_moment() {
        let page = "https://www.youtube.com/watch?v=abc&t=3s";
        let t = [words("A comment below that says a few words", [0, 900, 700, 930]), link("https://www.youtube.com/watch?v=zzz", [900, 100, 1200, 300])];
        let player = [0, 80, 800, 600];
        assert_eq!(address(page, &t, "", &Shown::Area([10, 90, 790, 500]), Some((player, 72))).1.unwrap(), "https://www.youtube.com/watch?v=abc&t=72s");
        assert!(address(page, &t, "", &Shown::Area([0, 890, 700, 940]), Some((player, 72))).1.unwrap().contains("text=A%20comment"));
        assert_eq!(address(page, &t, "", &Shown::Area([905, 105, 1190, 290]), Some((player, 72))).0, "https://www.youtube.com/watch?v=zzz");
    }
    #[test]
    fn finds_a_picture_where_it_was_cut_out() {
        let (w, h) = (700, 500);
        let mut data = vec![250u8; w * h * 4];
        let mut seed = 7u32;
        for _ in 0..900 { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); let (x, y) = ((seed >> 8) as usize % (w - 9), (seed >> 18) as usize % (h - 9)); for dy in 0..7 { for dx in 0..5 { let n = ((y + dy) * w + x + dx) * 4; data[n..n + 3].copy_from_slice(&[(seed >> 3) as u8, (seed >> 11) as u8, (seed >> 5) as u8]) } } }
        let s = Dots { w, h, data };
        let cut = |x: usize, y: usize, w: usize, h: usize| Dots { w, h, data: (y..y + h).flat_map(|y| s.data[(y * s.w + x) * 4..(y * s.w + x + w) * 4].to_vec()).collect() };
        assert_eq!(find(&s, &cut(123, 77, 300, 200)), Some((123, 77)));
        let mut c = cut(400, 300, 90, 60);
        for n in 0..90 { c.data[n * 4..n * 4 + 3].copy_from_slice(&[0, 0, 255]) }
        assert_eq!(find(&s, &c), Some((400, 300)), "a line drawn around it doesn't matter");
        assert_eq!(find(&s, &s_like(&s)), Some((0, 0)), "all of it");
        assert_eq!(find(&s, &Dots { w: 100, h: 100, data: vec![250; 40_000] }), None, "nothing to see in it");
        c.data.iter_mut().for_each(|b| *b = b.wrapping_mul(3).wrapping_add(40));
        assert_eq!(find(&s, &c), None);
    }
    fn s_like(s: &Dots) -> Dots { Dots { w: s.w, h: s.h, data: s.data.clone() } }
}
