//! Where Carbon keeps its data. Only a build made with `--features release` (scripts/release.sh) is the
//! real Carbon; every other one has a folder of its own and never reads or changes the installed one's history.
use std::path::PathBuf;

const RELEASE: bool = cfg!(feature = "release");
pub fn is_release() -> bool { RELEASE }

/// Set for tests on a hidden desktop: what would reach outside Carbon's own windows is written down instead of done.
pub fn quiet() -> bool { cfg!(debug_assertions) && std::env::var_os("CARBON_QUIET").is_some() }
/// Writes a line down for those tests. Does nothing otherwise.
pub fn noted(what: &str, line: &str) {
    if !quiet() { return }
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data().join("did.txt")) { let _ = writeln!(f, "{what}\t{}", line.replace('\n', "\\n")); }
}

pub fn data() -> PathBuf {
    if let Some(p) = std::env::var_os("CARBON_DATA") { return p.into() }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(if RELEASE { "com.carbon.clipboard" } else { "com.carbon.rune-dev" })
}
