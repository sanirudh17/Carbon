/// Shared title formatting for clipboard entries.
/// Used both at capture time (clipboard_watcher) and for migrating
/// older entries that were stored with verbose raw titles (db.rs).

pub fn format_clean_title(text: &str, content_type: &str) -> String {
    // A line of ===== says nothing about what is under it, unless there is nothing else.
    let drawn = |l: &&str| crate::markdown::ruler(l).is_some();
    let words = text.lines().any(|l| !l.trim().is_empty() && !drawn(&l));
    let clean_single_line = text
        .lines()
        .filter(|l| !words || !drawn(l))
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");

    let sanitized = clean_single_line.trim();
    if sanitized.is_empty() {
        return "Empty clip".to_string();
    }

    match content_type {
        "color" => truncate_str(&sanitized.to_uppercase(), 24),
        "email" => truncate_str(sanitized, 40),
        "code" => truncate_str(sanitized, 40),
        "link" => truncate_str(sanitized, 45),
        "image" => "Image".to_string(),
        "file" => {
            let lines: Vec<&str> = text
                .lines()
                .map(|l| l.trim().trim_matches('"'))
                .filter(|l| !l.is_empty())
                .collect();
            if lines.len() > 1 {
                format!("{} files", lines.len())
            } else {
                let path = std::path::Path::new(lines.first().copied().unwrap_or(sanitized));
                path.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| sanitized.to_string())
            }
        }
        _ => truncate_str(sanitized, 40),
    }
}

pub fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut truncated: String = s.chars().take(max_chars).collect();
        truncated.push('…');
        truncated
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_ruler_is_no_title() {
        let t = |s| super::format_clean_title(s, "text");
        assert_eq!(t("=====\n1. INTRO\n=====\n\nHi."), "1. INTRO Hi.");
        assert_eq!(t("====="), "=====");
        assert_eq!(t("# One\ntwo"), "# One two");
    }
}
