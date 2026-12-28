//! PP-OCRv6 Small, downloaded only when someone asks for it; lazy, serialized ONNX Runtime CPU inference.
use oar_ocr::{core::config::OrtSessionConfig, domain::tasks::TextDetectionConfig,
    prelude::*, processors::LimitType};
use std::{path::{Path, PathBuf}, sync::{Mutex, OnceLock}};

const MAX_PIXELS: u64 = 40_000_000;
const TILE_HEIGHT: u32 = 1024;
const OVERLAP: u32 = 128;
static ROOT: OnceLock<PathBuf> = OnceLock::new();
static ENGINE: Mutex<Option<OAROCR>> = Mutex::new(None);

#[derive(Clone, Debug)]
pub struct OcrOutput {
    pub text: String,
    pub line_count: usize,
    pub word_count: usize,
    /// The table in it, if it is one.
    pub table: Option<crate::table::Table>,
}

/// Where the model files are kept: with Carbon's data, or where `CARBON_OCR` says in tests.
fn root() -> PathBuf {
    ROOT.get_or_init(|| {
        if cfg!(test) { return PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/ocr")) }
        if let Some(p) = std::env::var_os("CARBON_OCR") { return p.into() }
        // Carbon 0.1 came with the same files beside the app, so nobody updating from it downloads them again.
        let (own, beside) = (crate::paths::data().join("ocr"), std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("ocr"))));
        beside.filter(|b| !whole(&own) && whole(b)).unwrap_or(own)
    }).clone()
}

/// A file of the reader: its name, size and SHA-256, and where it comes from.
struct Part { name: &'static str, size: u64, sha: &'static str, from: From }
enum From {
    Whole(&'static str),
    /// One file inside ONNX Runtime's 83 MB archive: where its compressed bytes start, and how many.
    Packed(u64, u64),
}
const RUNTIME: &str = "https://github.com/microsoft/onnxruntime/releases/download/v1.31.0/onnxruntime-win-x64-1.31.0.zip";
const PARTS: [Part; 6] = [
    Part { name: "ONNX-Runtime-LICENSE.txt", size: 1094, sha: "c250d6278f0b47a6439fb7592b08b58a55eb9f535aa49a1db63211c3f982b674", from: From::Packed(82_845_242, 637) },
    Part { name: "ONNX-Runtime-ThirdPartyNotices.txt", size: 344_457, sha: "c53a76501ef60db6f865f20599f220761201ac4057683acefdab37d861b86622", from: From::Packed(82_850_040, 32_416) },
    Part { name: "ppocrv6_dict.txt", size: 74_947, sha: "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d", from: From::Whole("https://www.modelscope.cn/models/greatv/oar-ocr/resolve/master/ppocrv6_dict.txt") },
    Part { name: "onnxruntime.dll", size: 17_253_176, sha: "0c42dc4e278f0968fdf9ebf1b1e54a74c657a9942e70803e453c91993451cf4c", from: From::Packed(221_123, 6_178_013) },
    Part { name: "pp-ocrv6_small_det.onnx", size: 9_880_512, sha: "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e", from: From::Whole("https://www.modelscope.cn/models/greatv/oar-ocr/resolve/master/pp-ocrv6_small_det.onnx") },
    Part { name: "pp-ocrv6_small_rec.onnx", size: 21_159_378, sha: "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634", from: From::Whole("https://www.modelscope.cn/models/greatv/oar-ocr/resolve/master/pp-ocrv6_small_rec.onnx") },
];
/// Bytes to download for all of it.
pub const SIZE: u64 = 637 + 32_416 + 74_947 + 6_178_013 + 9_880_512 + 21_159_378;
const LICENCE: &[u8] = include_bytes!("../../assets/ocr/PP-OCR-LICENSE.txt");

fn whole(root: &Path) -> bool { PARTS.iter().all(|p| root.join(p.name).metadata().is_ok_and(|m| m.len() == p.size)) }
/// Whether everything needed to read a picture is here.
pub fn ready() -> bool { whole(&root()) }

fn unpack(data: &[u8], size: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut out = Vec::with_capacity(size as usize);
    flate2::read::DeflateDecoder::new(data).take(size + 1).read_to_end(&mut out).map_err(|_| "The download was damaged. Try again.".to_owned())?;
    Ok(out)
}
/// Gets the files that aren't here yet. Each is checked against its known SHA-256 before it is kept,
/// so a broken or changed file never runs. `tick` hears how many bytes have come; false stops it.
pub fn download(tick: &mut dyn FnMut(u64, u64) -> bool) -> Result<(), String> { download_to(&root(), tick) }
fn download_to(root: &Path, tick: &mut dyn FnMut(u64, u64) -> bool) -> Result<(), String> {
    use sha2::Digest;
    let disk = |e: std::io::Error| format!("Couldn’t save the files: {e}");
    std::fs::create_dir_all(root).map_err(disk)?;
    let mut before = 0;
    for p in &PARTS {
        let (url, part, cost) = match p.from { From::Whole(u) => (u, None, p.size), From::Packed(at, len) => (RUNTIME, Some((at, len)), len) };
        let to = root.join(p.name);
        if !std::fs::read(&to).is_ok_and(|b| hex::encode(sha2::Sha256::digest(&b)) == p.sha) {
            let raw = crate::net::get(url, part, cost, &mut |n| tick(before + n, SIZE))?;
            let data = if part.is_some() { unpack(&raw, p.size)? } else { raw };
            if hex::encode(sha2::Sha256::digest(&data)) != p.sha { return Err("A file didn’t arrive as it should have, so it wasn’t kept. Try again.".into()) }
            let half = to.with_extension("part");
            std::fs::write(&half, &data).and_then(|_| std::fs::rename(&half, &to)).map_err(disk)?;
        }
        before += cost;
        if !tick(before, SIZE) { return Err("Stopped.".into()) }
    }
    std::fs::write(root.join("PP-OCR-LICENSE.txt"), LICENCE).map_err(disk)
}
/// Deletes the downloaded files. Windows keeps the runtime while it is loaded, so then it only steps
/// aside and `tidy` deletes it next time.
pub fn remove() -> Result<(), String> {
    if let Ok(mut e) = ENGINE.lock() { *e = None }
    let root = root();
    for name in PARTS.iter().map(|p| p.name).chain(["PP-OCR-LICENSE.txt"]) {
        let file = root.join(name);
        if file.exists() && std::fs::remove_file(&file).is_err() {
            let aside = root.join(format!("old-{}", chrono::Utc::now().timestamp_millis()));
            std::fs::rename(&file, aside).map_err(|e| format!("Couldn’t remove {name}: {e}"))?;
        }
    }
    Ok(())
}
/// Clears what the last removal or a stopped download had to leave.
pub fn tidy() {
    for f in std::fs::read_dir(root()).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if name.starts_with("old-") || name.ends_with(".part") { std::fs::remove_file(f.path()).ok(); }
    }
}

fn resource_root() -> Result<PathBuf, String> {
    let root = root();
    if whole(&root) { Ok(root) } else { Err("Download “Text in images” in Settings, under Behavior, to read pictures.".into()) }
}

fn validate_buffer(rgba: &[u8], w: u32, h: u32) -> Result<(), String> {
    let pixels = u64::from(w) * u64::from(h);
    if pixels == 0 || pixels > MAX_PIXELS || pixels * 4 != rgba.len() as u64 {
        return Err("Choose an image of up to 40 megapixels for text extraction.".into());
    }
    Ok(())
}

fn strips(height: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut top = 0;
    while top < height {
        let bottom = (top + TILE_HEIGHT).min(height);
        out.push((top, bottom));
        if bottom == height { break; }
        top = bottom - OVERLAP;
    }
    out
}

fn assemble_text(lines: Vec<String>) -> OcrOutput {
    // Preserve literal identifiers, punctuation, C#, percentages and flags.
    let text = lines.iter().map(|line| line.trim_end())
        .filter(|line| !line.trim().is_empty()).collect::<Vec<_>>().join("\n");
    OcrOutput { line_count: text.lines().count(), word_count: text.split_whitespace().count(), text, table: None }
}

pub fn recognize_rgba(rgba: &[u8], w: u32, h: u32) -> Result<OcrOutput, String> {
    validate_buffer(rgba, w, h)?;
    let mut guard = ENGINE.lock().map_err(|_| "Restart Carbon to reset text extraction.")?;
    if guard.is_none() {
        let root = resource_root()?;
        ort::init_from(root.join("onnxruntime.dll")).map_err(|e| format!("Couldn’t start reading pictures: {e}"))?.commit();
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
        *guard = Some(OAROCRBuilder::new(root.join("pp-ocrv6_small_det.onnx"),
            root.join("pp-ocrv6_small_rec.onnx"), root.join("ppocrv6_dict.txt"))
            .ort_session(OrtSessionConfig::new().with_intra_threads(threads).with_inter_threads(1))
            .text_detection_config(TextDetectionConfig {
                limit_side_len: Some(4096), limit_type: Some(LimitType::Max),
                max_side_len: Some(4096), box_threshold: 0.5, unclip_ratio: 1.6,
                ..Default::default()
            }).return_word_box(true).build().map_err(|e| format!("Could not load the bundled OCR model: {e}"))?);
    }
    let (mut lines, mut words) = (Vec::new(), Vec::new());
    for (top, bottom) in strips(h) {
        // Hidden RGB values of transparent pixels must not invent visible text.
        let image = image::RgbImage::from_fn(w, bottom - top, |x, y| {
            let p = &rgba[((y + top) as usize * w as usize + x as usize) * 4..];
            image::Rgb(std::array::from_fn(|c|
                ((p[c] as u32 * p[3] as u32 + 255 * (255 - p[3] as u32)) / 255) as u8))
        });
        let results = guard.as_ref().unwrap().predict(vec![image]).map_err(|e| format!("Text extraction failed: {e}"))?;
        for result in results {
            for region in result.text_regions {
                let center = (region.bounding_box.y_min() + region.bounding_box.y_max()) / 2.;
                // Split each overlap at its midpoint, retaining one copy.
                if top > 0 && center < (OVERLAP / 2) as f32 ||
                   bottom < h && center >= (bottom - top - OVERLAP / 2) as f32 { continue; }
                if region.confidence.unwrap_or(0.) >= 0.5 {
                    if let Some(text) = region.text {
                        let b = &region.bounding_box;
                        let letters: Vec<(f32, f32)> = region.word_boxes.iter().flatten().map(|b| (b.x_min(), b.x_max())).collect();
                        words.extend(split(&text, &letters, [b.x_min(), b.y_min() + top as f32, b.x_max(), b.y_max() + top as f32]));
                        lines.push(text.to_string());
                    }
                }
            }
        }
    }
    let gray = |x: usize, y: usize| { let p = &rgba[(y * w as usize + x) * 4..]; ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8 };
    let table = crate::table::find(&words, Some(&crate::table::Gray { w: w as usize, h: h as usize, at: &gray }));
    Ok(OcrOutput { table, ..assemble_text(lines) })
}
/// The words of a line and where each is, from where its letters are.
fn split(text: &str, letters: &[(f32, f32)], [x0, y0, x1, y1]: [f32; 4]) -> Vec<crate::table::Word> {
    let count = text.chars().count().max(1);
    // Letters without places are as wide as each other.
    let even = |n: usize| x0 + (x1 - x0) * n as f32 / count as f32;
    let at = |n: usize| if letters.len() == count { letters[n] } else { (even(n), even(n + 1)) };
    let mut out: Vec<crate::table::Word> = vec![];
    let mut fresh = true;
    for (n, c) in text.chars().enumerate() {
        if c.is_whitespace() { fresh = true; continue }
        let (a, b) = at(n);
        if fresh { out.push(crate::table::Word { text: String::new(), x0: a, y0, x1: b, y1, mids: vec![] }); fresh = false }
        if let Some(w) = out.last_mut() { w.text.push(c); w.x1 = b; w.mids.push((a + b) / 2.0) }
    }
    out
}

pub fn recognize_file(path: &Path) -> Result<OcrOutput, String> {
    // Reject oversized inputs before allocating a decompressed RGBA image.
    let reader = image::ImageReader::open(path).map_err(|e| format!("Could not open the image: {e}"))?
        .with_guessed_format().map_err(|e| e.to_string())?;
    let (w, h) = reader.into_dimensions().map_err(|e| format!("Could not read image dimensions: {e}"))?;
    if u64::from(w) * u64::from(h) > MAX_PIXELS || w == 0 || h == 0 {
        return Err("Choose an image of up to 40 megapixels for text extraction.".into());
    }
    let image = image::open(path).map_err(|e| format!("Could not decode the image: {e}"))?.to_rgba8();
    recognize_rgba(image.as_raw(), w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_identifiers_and_punctuation_are_preserved() {
        let out = assemble_text(vec!["C# 25% --dpi 300  ".into(), "  Hello  World".into(), "".into()]);
        assert_eq!(out.text, "C# 25% --dpi 300\n  Hello  World");
        assert_eq!((out.line_count, out.word_count), (2, 6));
    }
    #[test]
    fn dimensions_are_bounded_before_runtime_loading() {
        assert!(validate_buffer(&[], 0, 1).is_err());
        assert!(validate_buffer(&[0; 3], 1, 1).is_err());
        assert!(validate_buffer(&[], u32::MAX, u32::MAX).is_err());
        assert!(validate_buffer(&[0; 4], 1, 1).is_ok());
    }
    #[test]
    fn strips_cover_tall_images_with_symmetric_overlap() {
        let slices = strips(3000);
        assert_eq!(slices.first(), Some(&(0, 1024)));
        assert_eq!(slices.last().unwrap().1, 3000);
        for pair in slices.windows(2) { assert_eq!(pair[0].1 - pair[1].0, OVERLAP); }
        assert!(strips(0).is_empty());
        assert_eq!(strips(64), vec![(0, 64)]);
    }
    #[test]
    fn reads_a_picture() {
        // Drawn here with Windows' own text, so the test needs no picture file.
        use windows::Win32::{Foundation::*, Graphics::Gdi::*};
        let (w, h) = (520, 90);
        let px = unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            SelectObject(dc, bmp);
            let font = CreateFontW(-36, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 4, 0, windows::core::w!("Segoe UI"));
            SelectObject(dc, font);
            SetBkColor(dc, COLORREF(0xffffff));
            PatBlt(dc, 0, 0, w, h, WHITENESS);
            TextOutW(dc, 24, 20, &"Paste stack 42".encode_utf16().collect::<Vec<_>>());
            let mut v = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize).to_vec();
            v.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            v
        };
        assert_eq!(recognize_rgba(&px, w as u32, h as u32).unwrap().text, "Paste stack 42");
    }
}
