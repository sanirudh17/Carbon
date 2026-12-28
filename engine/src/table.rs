//! Finds the table in a picture: from where its words are, and from the lines and bands drawn behind them.
//! Whatever isn't clearly a table is none.
use serde::{Deserialize, Serialize};

pub type Cells = Vec<Vec<String>>;

/// A word and the box it stands in, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Word { pub text: String, pub x0: f32, pub y0: f32, pub x1: f32, pub y1: f32, /** About where the middle of each letter is. */ pub mids: Vec<f32> }
impl Word { fn mid(&self) -> f32 { (self.y0 + self.y1) / 2.0 } fn h(&self) -> f32 { self.y1 - self.y0 } }

/// A picture's light and dark, for finding the lines in it.
pub struct Gray<'a> { pub w: usize, pub h: usize, pub at: &'a dyn Fn(usize, usize) -> u8 }

/// Goes up whenever tables are read differently, so that pictures read before are read again.
pub const READER: u32 = 3;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Table { pub cells: Cells }

fn median(mut v: Vec<f32>) -> f32 { v.sort_by(f32::total_cmp); if v.is_empty() { 0.0 } else { v[v.len() / 2] } }

/// Words that belong together in a line, with no wide space between them.
#[derive(Clone, Debug)]
struct Run { words: Vec<Word> }
impl Run {
    fn x0(&self) -> f32 { self.words[0].x0 }
    fn x1(&self) -> f32 { self.words.iter().map(|w| w.x1).fold(0.0, f32::max) }
    fn text(&self) -> String { self.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ") }
}
struct Line { y0: f32, y1: f32, runs: Vec<Run>, /** The cuts no line is drawn at here, in a table that has them drawn: its cells there are one. */ open: Vec<usize> }

/// How wide one space is where every letter is as wide as the next, as in a terminal. `None` for other type.
fn typed(words: &[Word]) -> Option<f32> {
    let wide: Vec<f32> = words.iter().filter(|w| w.text.chars().count() >= 4).map(|w| (w.x1 - w.x0) / w.text.chars().count() as f32 / w.h()).collect();
    if wide.len() < 5 { return None }
    let mid = median(wide.clone());
    // Words of other type differ much more: "illicit" is half as wide as "commons".
    let near = wide.iter().filter(|w| (**w - mid).abs() < mid * 0.07).count();
    (near as f32 >= wide.len() as f32 * 0.85).then(|| mid * median(words.iter().map(Word::h).collect()))
}

/// Lines of text from top to bottom, each cut where its spaces are wide.
fn lines(words: &[Word], em: f32, space: f32) -> Vec<Line> {
    let mut order: Vec<&Word> = words.iter().collect();
    order.sort_by(|a, b| a.mid().total_cmp(&b.mid()));
    let mut rows: Vec<Vec<Word>> = vec![];
    for w in order {
        match rows.last_mut() {
            Some(r) if (w.mid() - r.iter().map(Word::mid).sum::<f32>() / r.len() as f32).abs() < em * 0.45 => r.push(w.clone()),
            _ => rows.push(vec![w.clone()]),
        }
    }
    rows.into_iter().map(|mut r| {
        r.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let (y0, y1) = (r.iter().map(|w| w.y0).fold(f32::MAX, f32::min), r.iter().map(|w| w.y1).fold(0.0, f32::max));
        // Large letters have large spaces.
        let em = median(r.iter().map(Word::h).collect()).max(em);
        let mut runs: Vec<Run> = vec![];
        for w in r {
            match runs.last_mut() { Some(run) if w.x0 - run.x1() < (em * 0.45).max(space) => run.words.push(w), _ => runs.push(Run { words: vec![w] }) }
        }
        Line { y0, y1, runs, open: vec![] }
    }).collect()
}

/// Where a drawn line or the edge of a band runs along `share` of the way from `a` to `b`. Steps close together are one.
fn rules(len: usize, a: usize, b: usize, share: f32, at: &dyn Fn(usize, usize) -> u8) -> Vec<f32> {
    if b <= a + 8 { return vec![] }
    let mut out: Vec<(f32, f32)> = vec![];
    for y in 1..len {
        let (mut up, mut down) = (0, 0);
        for x in a..b { let d = at(x, y) as i32 - at(x, y - 1) as i32; if d > 4 { up += 1 } else if d < -4 { down += 1 } }
        if up.max(down) as f32 >= (b - a) as f32 * share {
            let y = y as f32;
            match out.last_mut() { Some(l) if y - l.1 <= 4.0 => l.1 = y, _ => out.push((y, y)) }
        }
    }
    out.into_iter().map(|(a, b)| (a + b) / 2.0).collect()
}

/// The spaces no table line writes in, as cuts between columns. A line may cross one now and then: a heading over two columns does.
fn cuts(lines: &[&Line], em: f32, least: f32) -> Vec<(f32, f32)> {
    let table: Vec<&&Line> = lines.iter().filter(|l| l.runs.len() > 1).collect();
    if table.len() < 2 { return vec![] }
    let (x0, x1) = (table.iter().map(|l| l.runs[0].x0()).fold(f32::MAX, f32::min), table.iter().map(|l| l.runs[l.runs.len() - 1].x1()).fold(0.0, f32::max));
    let may = if table.len() >= 5 { (table.len() as f32 * 0.12).ceil() as usize } else if table.len() >= 3 { 1 } else { 0 };
    let steps = ((x1 - x0) / 1.0) as usize + 1;
    let mut full = vec![0usize; steps];
    for l in &table { for r in &l.runs { for n in (r.x0() - x0).max(0.0) as usize..=((r.x1() - x0) as usize).min(steps - 1) { full[n] += 1 } } }
    // First where nobody writes at all; a cut some line crosses counts only if it is as wide as the others.
    let gaps = |may: usize, least: f32| {
        let mut v: Vec<(usize, usize)> = vec![];
        let mut from = None;
        for n in 0..=steps {
            let free = n < steps && full[n] <= may;
            match (free, from) { (true, None) => from = Some(n), (false, Some(f)) => { if n < steps && f > 0 && (n - f) as f32 >= least { v.push((f, n)) } from = None } _ => {} }
        }
        v
    };
    let mut v = gaps(0, em * least);
    if may > 0 { for g in gaps(may, em * least.max(0.62)) { if !v.iter().any(|x| x.0 < g.1 && g.0 < x.1) { v.push(g) } } }
    v.sort_unstable();
    v.into_iter().map(|(a, b)| (x0 + a as f32, x0 + b as f32)).collect()
}

/// Puts what a line says into its columns. A run over a cut is parted there if there is a space to part it at.
fn place(line: &Line, cuts: &[f32], em: f32, row: &mut Vec<Vec<String>>) {
    // What stands in merged cells stands in the first of them.
    let col = |x: f32| { let mut c = cuts.iter().filter(|c| **c < x).count(); while c > 0 && line.open.contains(&(c - 1)) { c -= 1 } c };
    for r in &line.runs {
        // One that lies over a cut whole is a heading over both columns, and stands in the first.
        let mut at = if r.words.len() == 1 && col(r.x0() + 2.0) != col(r.x1() - 2.0) { col(r.x0() + 2.0) } else { col((r.x0() + r.words[0].x1) / 2.0) };
        let mut part: Vec<&Word> = vec![];
        let mut last: Option<&Word> = None;
        for w in &r.words {
            let c = if part.is_empty() { at } else { col((w.x0 + w.x1) / 2.0) };
            if c != at && last.is_some_and(|l| w.x0 - l.x1 > em * 0.36) {
                row[at].push(part.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
                (part, at) = (vec![], c);
            }
            part.push(w);
            last = Some(w);
        }
        if !part.is_empty() { row[at].push(part.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")) }
    }
}
fn blank(n: usize) -> Vec<Vec<String>> { vec![vec![]; n] }
fn joined(row: Vec<Vec<String>>) -> Vec<String> { row.into_iter().map(|c| c.join(" ")).collect() }

/// The lines of one band as rows of the table. `one`: a band is one row, however many lines its cells have.
fn rows_of(lines: &[&Line], cuts: &[f32], em: f32, one: bool, pitch: f32) -> Cells {
    let n = cuts.len() + 1;
    let mut out: Cells = vec![];
    let mut now = blank(n);
    for (i, l) in lines.iter().enumerate() {
        let mut row = blank(n);
        place(l, cuts, em, &mut row);
        // A line right under the last that leaves columns empty goes on with it.
        let near = i > 0 && l.y0 - lines[i - 1].y1 < pitch;
        let part = row.iter().any(Vec::is_empty) && row[0].is_empty() || row.iter().filter(|c| !c.is_empty()).count() == 1;
        if i > 0 && !(one || near && part) { out.push(joined(std::mem::replace(&mut now, blank(n)))) }
        for (a, b) in now.iter_mut().zip(row) { a.extend(b) }
    }
    if !lines.is_empty() { out.push(joined(now)) }
    out
}

/// Moves the ends of words to where their ink ends. The reader knows its letters' places only roughly, and the width
/// of a space decides whether it parts two words or two columns.
fn settle(words: &mut Vec<Word>, pic: &Gray) {
    let mut i = 0;
    while i < words.len() {
        // Words read as one line follow each other and share a box.
        let mut j = i + 1;
        while j < words.len() && words[j].y0 == words[i].y0 && words[j].y1 == words[i].y1 && words[j].x0 >= words[j - 1].x0 { j += 1 }
        let (y0, y1) = ((words[i].y0.max(0.0) as usize).min(pic.h), (words[i].y1.max(0.0) as usize).min(pic.h));
        let (x0, x1) = ((words[i].x0 - 3.0).max(0.0) as usize, ((words[j - 1].x1 + 3.0) as usize).min(pic.w));
        if y1 > y0 + 4 && x1 > x0 + 2 {
            let ink = ink(pic, (x0, x1), (y0, y1));
            let is = |x: usize| x >= x0 && x < x1 && ink[x - x0];
            if let Some(a) = (x0..x1).find(|x| is(*x)) { words[i].x0 = a as f32 }
            if let Some(b) = (x0..x1).rev().find(|x| is(*x)) { words[j - 1].x1 = b as f32 + 1.0 }
            for n in i + 1..j {
                let wide = |w: &Word| (w.x1 - w.x0) / w.text.chars().count().max(1) as f32;
                let (l, r) = (wide(&words[n - 1]), wide(&words[n]));
                let from = (words[n - 1].x1 - l * 2.2).max(words[n - 1].x0) as usize;
                let to = ((words[n].x0 + r * 2.2).min(words[n].x1) as usize).min(x1);
                let (mut best, mut start) = ((0, 0), None);
                for x in from.max(x0)..=to {
                    if x < to && !is(x) { start.get_or_insert(x); } else if let Some(s) = start.take() && x - s > best.1 - best.0 { best = (s, x) }
                }
                if best.1 > best.0 {
                    while best.0 > x0 && !is(best.0 - 1) { best.0 -= 1 }
                    while best.1 < x1 && !is(best.1) { best.1 += 1 }
                    (words[n - 1].x1, words[n].x0) = (best.0 as f32, best.1 as f32);
                }
            }
            // The reader can miss a wide space altogether.
            let wide = ((y1 - y0) as f32 * 0.5) as usize;
            let mut n = i;
            while n < j {
                let w = &words[n];
                let (a, b) = (w.x0 as usize, (w.x1 as usize).min(x1));
                let gap = (a..b).filter(|x| !is(*x) && (*x == a || is(*x - 1))).map(|x| (x, (x..b).find(|y| is(*y)).unwrap_or(b))).filter(|g| g.0 > a && g.1 < b && g.1 - g.0 > wide).max_by_key(|g| g.1 - g.0);
                let at = gap.map(|g| w.mids.iter().filter(|m| **m < (g.0 + g.1) as f32 / 2.0).count()).filter(|at| *at > 0 && *at < w.mids.len() && w.mids.len() == w.text.chars().count());
                if let (Some(g), Some(at)) = (gap, at) {
                    let mut right = w.clone();
                    (right.text, right.x0, right.mids) = (w.text.chars().skip(at).collect(), g.1 as f32, w.mids[at..].to_vec());
                    let left = &mut words[n];
                    (left.text, left.x1) = (left.text.chars().take(at).collect(), g.0 as f32);
                    left.mids.truncate(at);
                    words.insert(n + 1, right);
                    j += 1;
                    continue;
                }
                n += 1;
            }
        }
        i = j;
    }
    // Two boxes of a line can overlap; the right one then starts with the end of the left one, and with a space.
    for n in 0..words.len() {
        let w = &words[n];
        let Some(end) = words.iter().filter(|v| (v.mid() - w.mid()).abs() < w.h() * 0.4 && v.x0 < w.x0 && v.x1 >= w.x0 && v.x1 < w.x1).map(|v| v.x1).reduce(f32::max) else { continue };
        let (from, to) = (end as usize, (w.x1 as usize).min(pic.w));
        let (y0, y1) = (w.y0.max(0.0) as usize, (w.y1 as usize).min(pic.h));
        if to > from + 2 && y1 > y0 + 4 && let Some(at) = ink(pic, (from, to), (y0, y1)).iter().position(|x| *x) { words[n].x0 = (from + at) as f32 }
    }
    words.iter_mut().for_each(|w| w.x1 = w.x1.max(w.x0 + 1.0));
}
/// Which columns of a box have something written in them.
fn ink(pic: &Gray, (x0, x1): (usize, usize), (y0, y1): (usize, usize)) -> Vec<bool> {
    let mut count = [0usize; 256];
    for y in y0..y1 { for x in x0..x1 { count[(pic.at)(x, y) as usize] += 1 } }
    let ground = (0..256).max_by_key(|g| count[*g]).unwrap_or(255) as i32;
    let far = (0..256).filter(|g| count[*g] > 0).map(|g| (g as i32 - ground).abs()).max().unwrap_or(0);
    let least = (far / 4).max(14);
    // A drawn line goes all the way down; letters don't.
    (x0..x1).map(|x| { let n = (y0..y1).filter(|y| ((pic.at)(x, *y) as i32 - ground).abs() > least).count(); n > 0 && n < y1 - y0 - 1 }).collect()
}

/// The table in a picture, if there is one.
pub fn find(words: &[Word], pic: Option<&Gray>) -> Option<Table> {
    let words: Vec<Word> = words.iter().filter(|w| !w.text.trim().is_empty() && w.x1 > w.x0 && w.y1 > w.y0).cloned().collect();
    if words.len() < 4 { return None }
    let mut words = words;
    if let Some(p) = pic { settle(&mut words, p) }
    let em = median(words.iter().map(Word::h).collect()).max(4.0);
    // Up to here a space only parts two words; two of them already part columns.
    let space = typed(&words).map_or(0.0, |w| w * 1.75);
    let mut all = lines(&words, em, space);

    // The longest stretch of lines with several parts. Between them, single parts may be cells that go on.
    let mut best: Option<(usize, usize, usize)> = None;
    let mut from = 0;
    while from < all.len() {
        if all[from].runs.len() < 2 { from += 1; continue }
        let (mut to, mut n, mut i) = (from, 1, from + 1);
        let tall = |l: &Line| median(l.runs.iter().flat_map(|r| &r.words).map(Word::h).collect());
        // A headline isn't a row of what stands over or under it.
        while i < all.len() && tall(&all[i]).max(tall(&all[from])) < tall(&all[i]).min(tall(&all[from])) * 1.7 && all[i].y0 - all[i - 1].y1 < em * 5.0 && i - to <= 3 { if all[i].runs.len() > 1 { to = i; n += 1 } i += 1 }
        if best.is_none_or(|b| n > b.2) { best = Some((from, to, n)) }
        from = to + 1;
    }
    let (from, mut to, n) = best?;
    if n < 2 { return None }
    let (mut from, x0) = (from, all[from..=to].iter().map(|l| l.runs[0].x0()).fold(f32::MAX, f32::min));
    let x1 = all[from..=to].iter().map(|l| l.runs[l.runs.len() - 1].x1()).fold(0.0, f32::max);

    // What is drawn behind the words.
    let (mut flat, mut upright, mut framed) = (vec![], vec![], false);
    if let Some(p) = pic {
        let (a, b) = ((x0.max(0.0) as usize).min(p.w), (x1 as usize).min(p.w));
        flat = rules(p.h, a, b, 0.86, &|x, y| (p.at)(x, y));
        // Upright lines are looked for only as far down as the table goes.
        let (top, bottom) = (flat.iter().copied().filter(|y| *y < all[from].y0 + 1.0).fold(None, |_, y| Some(y)).unwrap_or(all[from].y0), flat.iter().copied().find(|y| *y > all[to].y1 - 1.0).unwrap_or(all[to].y1));
        let down = |share| rules(p.w, top as usize + 1, (bottom as usize).min(p.h), share, &|y, x| (p.at)(x, y));
        upright = down(0.86);
        framed = upright.iter().any(|x| *x <= x0) && upright.iter().any(|x| *x >= x1);
        // In a drawn grid a line stops where cells are merged, as at a heading over two columns.
        if framed { upright = down(0.5) }
        upright.retain(|x| *x > x0 && *x < x1);
        // The edges of a card around a table are no grid.
        framed &= !upright.is_empty();
        // Cells of one part at either end belong to it if lines are drawn around them as around the rest.
        if flat.len() > 2 && !upright.is_empty() {
            while from > 0 && flat.iter().any(|y| *y > all[from - 1].y1 - 1.0 && *y < all[from].y0 + 1.0) && flat.iter().any(|y| *y < all[from - 1].y0 && all[from - 1].y0 - *y < em * 1.5) { from -= 1 }
            while to + 1 < all.len() && flat.iter().any(|y| *y > all[to].y1 - 1.0 && *y < all[to + 1].y0 + 1.0) && flat.iter().any(|y| *y > all[to + 1].y1 && *y - all[to + 1].y1 < em * 1.5) { to += 1 }
        }
        // The last row may go on in lines of one part.
        while to + 1 < all.len() && all[to + 1].y0 - all[to].y1 < em * 0.9 && flat.iter().any(|y| *y > all[to + 1].y1 - 1.0) && !flat.iter().any(|y| *y > all[to].y1 - 1.0 && *y < all[to + 1].y0 + 1.0) && flat.len() > 1 { to += 1 }
    }
    // Without lines, what stands close under the last row and not under its first column goes on with it.
    let close = all[from..=to].windows(2).map(|p| p[1].y0 - p[0].y1).fold(f32::MAX, f32::min);
    while to + 1 < all.len() && close < em * 0.6 && all[to + 1].y0 - all[to].y1 < close + em * 0.25 && all[to + 1].runs[0].x0() > x0 + em * 1.5 && all[to + 1].runs[0].x1() <= x1 + em { to += 1 }
    let body: Vec<&Line> = all[from..=to].iter().collect();
    let marks: Vec<f32> = flat.into_iter().filter(|y| *y > body[0].y0 && *y < body[body.len() - 1].y1).collect();
    let gaps = cuts(&body, em, (if marks.len() > 1 || !upright.is_empty() { 0.3f32 } else { 0.6 }).max(space / em));
    // Drawn lines between columns say it for sure when they go around the whole table, or when there is one for every
    // space. Else, as with one line after the first column, wide spaces without a line count as well.
    let cut = if upright.is_empty() { gaps.iter().map(|g| (g.0 + g.1) / 2.0).collect() } else if framed || upright.len() >= gaps.len() { upright } else {
        let wide = cuts(&body, em, 1.0f32.max(space / em));
        let mut v: Vec<f32> = wide.iter().filter(|g| !upright.iter().any(|x| *x > g.0 - 2.0 && *x < g.1 + 2.0)).map(|g| (g.0 + g.1) / 2.0).chain(upright.iter().copied()).collect();
        v.sort_by(f32::total_cmp);
        v
    };
    if cut.is_empty() { return None }
    if framed && let Some(p) = pic {
        let drawn = |l: &Line, x: f32| {
            let (y0, y1) = ((l.y0.max(0.0) as usize).min(p.h), (l.y1 as usize).min(p.h));
            ((x as usize).saturating_sub(2)..=x as usize + 2).any(|x| x > 0 && x < p.w && (y0..y1).filter(|y| (p.at)(x, *y).abs_diff((p.at)(x - 1, *y)) > 4).count() as f32 > (y1 - y0) as f32 * 0.8)
        };
        for l in &mut all[from..=to] { l.open = (0..cut.len()).filter(|n| !drawn(l, cut[*n])).collect() }
    }
    let body: Vec<&Line> = all[from..=to].iter().collect();
    let mut bands: Vec<Vec<&Line>> = vec![vec![]; marks.len() + 1];
    for l in &body { bands[marks.iter().filter(|m| **m < (l.y0 + l.y1) / 2.0).count()].push(l) }
    bands.retain(|b| !b.is_empty());
    let tall = |b: &Vec<&Line>| b[b.len() - 1].y1 - b[0].y0;
    let usual = median(bands.iter().map(tall).collect());
    let spaces: Vec<f32> = body.windows(2).map(|p| p[1].y0 - p[0].y1).collect();
    // Without lines, wrapped cells show by being closer than the rows are.
    let pitch = { let (least, most) = (spaces.iter().copied().fold(f32::MAX, f32::min), spaces.iter().copied().fold(f32::MIN, f32::max)); if most - least > em * 0.4 { (least + most) / 2.0 } else { f32::MIN } };
    let mut cells: Cells = vec![];
    for b in &bands {
        let counts: Vec<usize> = { let mut c = vec![0; cut.len() + 1]; for l in b { let mut r = blank(cut.len() + 1); place(l, &cut, em, &mut r); for (n, x) in r.iter().enumerate() { c[n] += usize::from(!x.is_empty()) } } c };
        let one = b.len() == 1 || bands.len() >= 3 && (counts.contains(&1) || tall(b) < usual * 1.4) && tall(b) < usual * 6.0;
        cells.extend(rows_of(b, &cut, em, one, pitch));
    }
    cells.retain(|r| r.iter().any(|c| !c.is_empty()));
    let used: Vec<bool> = (0..=cut.len()).map(|c| cells.iter().any(|r| !r[c].is_empty())).collect();
    for r in &mut cells { let mut n = 0; r.retain(|_| { n += 1; used[n - 1] }) }
    sure(&cells, marks.len()).then_some(Table { cells })
}

/// Whether these cells are a table and not text that happens to stand in columns.
fn sure(cells: &Cells, marks: usize) -> bool {
    let (rows, cols) = (cells.len(), cells.first().map_or(0, Vec::len));
    if rows < 2 || cols < 2 || (rows == 2 && cols == 2 && marks == 0) { return false }
    let full: Vec<&String> = cells.iter().flatten().filter(|c| !c.is_empty()).collect();
    let share = full.len() as f32 / (rows * cols) as f32;
    if share < 0.4 { return false }
    // Prose in two columns fills every cell with a line of words, and nothing in it is short.
    let words: Vec<usize> = full.iter().map(|c| c.split_whitespace().count()).collect();
    let long = words.iter().filter(|n| **n >= 5).count() as f32 / full.len() as f32;
    if marks < 2 && long > 0.6 { return false }
    // A column with something in one row only is an icon or a stray word, not a column.
    (0..cols).filter(|c| cells.iter().filter(|r| !r[*c].is_empty()).count() >= 2).count() >= 2
}

// ---- As something other apps take ----

/// For spreadsheets: a tab between cells, quoted only where a cell would fall apart.
pub fn tsv(cells: &Cells) -> String {
    cells.iter().map(|r| r.iter().map(|c| if c.contains(['\t', '\n', '"']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.clone() }).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\r\n")
}
/// For notes and coding agents, with the columns lined up. The first row is the heading, as Markdown has to have one.
pub fn markdown(cells: &Cells) -> String {
    let safe: Cells = cells.iter().map(|r| r.iter().map(|c| c.replace('\\', "\\\\").replace('|', "\\|").replace('\n', "<br>")).collect()).collect();
    let cols = safe.iter().map(Vec::len).max().unwrap_or(0);
    let wide: Vec<usize> = (0..cols).map(|c| safe.iter().filter_map(|r| r.get(c)).map(|x| x.chars().count()).max().unwrap_or(0).max(3)).collect();
    let line = |r: &Vec<String>| format!("|{}", wide.iter().enumerate().map(|(n, w)| { let x = r.get(n).map_or("", |x| x); format!(" {x}{} |", " ".repeat(w - x.chars().count())) }).collect::<String>());
    let mut out: Vec<String> = safe.iter().map(line).collect();
    if !out.is_empty() { out.insert(1, format!("|{}", wide.iter().map(|w| format!(" {} |", "-".repeat(*w))).collect::<String>())) }
    out.join("\n")
}
/// What a spreadsheet would change by itself: zeros in front, long numbers, and what it takes for a formula.
fn keeps(c: &str) -> bool {
    let t = c.trim();
    let digits = t.chars().filter(char::is_ascii_digit).count();
    let number = !t.is_empty() && t.chars().all(|c| c.is_ascii_digit());
    let signed = t.len() > 1 && t.starts_with(['+', '-']) && t[1..].chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '%'));
    number && t.len() > 1 && t.starts_with('0') || number && digits > 11 || (t.starts_with(['=', '+', '-', '@']) && !signed)
}
pub fn html(cells: &Cells) -> String {
    let safe = |c: &str| c.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>");
    let rows: String = cells.iter().map(|r| format!("<tr>{}</tr>", r.iter().map(|c| format!("<td{}>{}</td>", if keeps(c) { " style=\"mso-number-format:'\\@'\"" } else { "" }, safe(c))).collect::<String>())).collect();
    format!("<table>{rows}</table>")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn w(text: &str, x: f32, y: f32) -> Word { Word { text: text.into(), x0: x, y0: y, x1: x + text.len() as f32 * 8.0, y1: y + 16.0, mids: vec![] } }
    fn c(rows: &[&[&str]]) -> Cells { rows.iter().map(|r| r.iter().map(|x| (*x).to_owned()).collect()).collect() }
    #[test]
    fn words_in_columns_are_a_table() {
        let words = [w("Name", 10., 10.), w("Age", 120., 10.), w("Ann", 10., 40.), w("Lee", 38., 40.), w("41", 120., 40.), w("Bo", 10., 70.), w("7", 120., 70.)];
        assert_eq!(find(&words, None).unwrap().cells, c(&[&["Name", "Age"], &["Ann Lee", "41"], &["Bo", "7"]]));
    }
    #[test]
    fn a_line_of_text_is_not() {
        assert_eq!(find(&[w("just", 10., 10.), w("some", 46., 10.), w("words", 82., 10.), w("here", 10., 30.)], None), None);
        assert_eq!(find(&[], None), None);
        assert_eq!(find(&vec![w("a", 1., 1.); 40], None), None);
    }
    /// A terminal's table: its spaces stand under each other, and only the drawn lines part columns.
    #[test]
    fn drawn_lines_count_more_than_spaces() {
        let (l, m, r, rows) = (4usize, 300usize, 640usize, [4usize, 44, 84, 124, 164]);
        let bar = |x: usize, y: usize| (4..=164).contains(&y) && (x == l || x == r || x == m && y > 44) || rows.contains(&y) && (l..=r).contains(&x);
        let at = |x: usize, y: usize| if bar(x, y) { 200u8 } else { 0 };
        let mut words = vec![];
        // Each letter 10 wide, each space one letter. The first row is one cell over both columns.
        for (y, x, text) in [(16., 20., "Both of the checks here"), (56., 20., "Open and real files"), (56., 320., "each is done as told"), (96., 20., "Type and make edits"), (96., 320., "more in here is good"), (136., 20., "Move and some other"), (136., 320., "last of them is fine")] {
            let mut x: f32 = x;
            for t in text.split(' ') { let w = t.len() as f32 * 10.0; words.push(Word { text: t.into(), x0: x, y0: y, x1: x + w - 1.0, y1: y + 18.0, mids: vec![] }); x += w + 10.0 }
        }
        let got = find(&words, Some(&Gray { w: 660, h: 180, at: &|x, y| if words.iter().any(|w| w.x0 as usize <= x && x < w.x1 as usize && w.y0 as usize + 3 <= y && y < w.y1 as usize - 3) { 250 } else { at(x, y) } })).unwrap();
        assert_eq!(got.cells, c(&[&["Both of the checks here", ""], &["Open and real files", "each is done as told"], &["Type and make edits", "more in here is good"], &["Move and some other", "last of them is fine"]]));
    }
    #[test]
    fn gives_what_other_apps_take() {
        let t = c(&[&["Code", "Say"], &["007", "a|b"], &["=1+1", "<i>\"x\""]]);
        assert_eq!(tsv(&t), "Code\tSay\r\n007\ta|b\r\n=1+1\t\"<i>\"\"x\"\"\"");
        assert_eq!(markdown(&t), "| Code | Say    |\n| ---- | ------ |\n| 007  | a\\|b   |\n| =1+1 | <i>\"x\" |");
        let h = html(&t);
        assert!(h.contains("<td style=\"mso-number-format:'\\@'\">007</td>") && h.contains("&lt;i&gt;") && h.matches("mso-number").count() == 2, "{h}");
        assert_eq!(["12", "0", "-3", "+12", "0.5", "-12%", "1,204"].map(keeps), [false; 7]);
        assert_eq!(["00417", "4006381333931", "=A1", "@x", "-cmd"].map(keeps), [true; 5]);
    }
    /// Every picture `scripts/tables.py` draws, read for real. They aren't kept, so without them there is nothing to do.
    #[test]
    fn reads_tables_in_pictures() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/tables");
        let Ok(truth) = std::fs::read(dir.join("truth.json")) else { return };
        let truth: std::collections::BTreeMap<String, Option<Cells>> = serde_json::from_slice(&truth).unwrap();
        let mut bad = vec![];
        let only = std::env::var("TABLES").unwrap_or_default();
        for (name, want) in truth.iter().filter(|x| x.0.contains(&only)) {
            let t = std::time::Instant::now();
            let got = crate::ocr::recognize_file(&dir.join(format!("{name}.png"))).unwrap();
            let have = got.table.map(|t| t.cells);
            println!("{} {name} {} ms", if have == *want { "ok  " } else { "not the same:" }, t.elapsed().as_millis());
            // The reader itself now and then leaves out a space or takes a small letter for a large one.
            let bare = |t: &Option<Cells>| t.as_ref().map(|t| t.iter().map(|r| r.iter().map(|c| c.replace(' ', "").to_lowercase()).collect::<Vec<_>>()).collect::<Vec<_>>());
            if bare(&have) != bare(want) { println!("  want {want:?}\n  have {have:?}"); bad.push(name.clone()) }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }
}
