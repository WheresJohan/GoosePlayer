use std::path::{Path, PathBuf};

pub fn sanitize_stem(input: &str) -> String {
    let without_extension = match Path::new(input).extension() {
        Some(_) => Path::new(input)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| input.to_string()),
        None => input.to_string(),
    };
    let mut cleaned = String::new();
    for ch in without_extension.chars() {
        if ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            cleaned.push('-');
        } else {
            cleaned.push(ch);
        }
    }
    let cleaned = cleaned.trim().trim_matches('.').trim().to_string();
    let cleaned = cleaned.replace("  ", " ");
    if cleaned.is_empty() {
        "GoosePlayer".into()
    } else {
        cleaned.chars().take(120).collect()
    }
}

pub fn target_path(dir: &Path, stem: &str, stamp: &str) -> PathBuf {
    let base = format!("{} - {}", sanitize_stem(stem), sanitize_stem(stamp));
    let mut candidate = dir.join(format!("{base}.png"));
    let mut index = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{base} ({index}).png"));
        index += 1;
    }
    candidate
}

pub fn copy_png_to_clipboard(path: &Path) -> Result<(), String> {
    let image = image::open(path)
        .map_err(|e| format!("Could not read the screenshot: {e}"))?
        .to_rgba8();
    let (width, height) = image.dimensions();
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("Could not open the clipboard: {e}"))?;
    clipboard
        .set_image(arboard::ImageData {
            width: width as usize,
            height: height as usize,
            bytes: std::borrow::Cow::Owned(image.into_raw()),
        })
        .map_err(|e| format!("Could not copy the screenshot: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lose_their_extension_and_invalid_characters() {
        assert_eq!(sanitize_stem(r"Movie: The Sequel?.mkv"), "Movie- The Sequel-");
        assert_eq!(sanitize_stem("   "), "GoosePlayer");
        assert_eq!(sanitize_stem("S01E02"), "S01E02");
    }

    #[test]
    fn existing_names_are_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("goose-shots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let first = target_path(&dir, "Movie", "20261205-120000");
        std::fs::write(&first, b"x").unwrap();
        let second = target_path(&dir, "Movie", "20261205-120000");
        assert_ne!(first, second);
        assert!(second.to_string_lossy().contains("(2)"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
