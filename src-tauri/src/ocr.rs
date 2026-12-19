//! F10.1: text in a paused picture, recognised by Windows' own offline OCR.
//! The picture is a capture of the player's own frame (subtitles included),
//! written into the app's temp folder and removed after the read.

use std::path::Path;

use serde::Serialize;
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::{FileAccessMode, StorageFile};

#[derive(Serialize)]
pub struct OcrLine {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Serialize)]
pub struct OcrText {
    pub text: String,
    pub lines: Vec<OcrLine>,
    pub width: f64,
    pub height: f64,
}

#[derive(Serialize)]
pub struct OcrLanguage {
    pub tag: String,
    pub name: String,
}

pub fn languages() -> Vec<OcrLanguage> {
    let mut out = Vec::new();
    let Ok(list) = OcrEngine::AvailableRecognizerLanguages() else {
        return out;
    };
    let Ok(size) = list.Size() else {
        return out;
    };
    for index in 0..size {
        let Ok(language) = list.GetAt(index) else {
            continue;
        };
        let tag = language
            .LanguageTag()
            .map(|value| value.to_string())
            .unwrap_or_default();
        let name = language
            .DisplayName()
            .map(|value| value.to_string())
            .unwrap_or_else(|_| tag.clone());
        if !tag.is_empty() {
            out.push(OcrLanguage { tag, name });
        }
    }
    out
}

pub fn recognize(path: &Path, tag: Option<&str>) -> Result<OcrText, String> {
    // F10.1 code-delta #4: one bound for the whole WinRT chain. A wedged OCR
    // call returns a clean error instead of holding the command forever. The
    // worker thread may stay parked; nothing waits on it.
    let path = path.to_path_buf();
    let tag = tag.map(|value| value.to_string());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("goose-ocr".into())
        .spawn(move || {
            let _ = sender.send(recognize_inner(&path, tag.as_deref()));
        })
        .map_err(|error| format!("The text reader could not start: {error}"))?;
    match receiver.recv_timeout(std::time::Duration::from_secs(20)) {
        Ok(result) => result,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            Err("The text read took too long. Try again with a smaller picture.".into())
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            Err("The text reader stopped without an answer.".into())
        }
    }
}

fn recognize_inner(path: &Path, tag: Option<&str>) -> Result<OcrText, String> {
    let path = HSTRING::from(path.to_string_lossy().to_string());
    let file = StorageFile::GetFileFromPathAsync(&path)
        .and_then(|operation| operation.get())
        .map_err(|error| format!("The picture could not be opened for text recognition: {error}"))?;
    let stream = file
        .OpenAsync(FileAccessMode::Read)
        .and_then(|operation| operation.get())
        .map_err(|error| format!("The picture could not be read: {error}"))?;
    let decoder = BitmapDecoder::CreateAsync(&stream)
        .and_then(|operation| operation.get())
        .map_err(|error| format!("The picture could not be decoded: {error}"))?;
    let bitmap = decoder
        .GetSoftwareBitmapAsync()
        .and_then(|operation| operation.get())
        .map_err(|error| format!("The picture could not be decoded: {error}"))?;

    let engine = match tag.map(|value| value.trim()).filter(|value| !value.is_empty()) {
        Some(value) => {
            let language = Language::CreateLanguage(&HSTRING::from(value))
                .map_err(|_| language_message())?;
            OcrEngine::TryCreateFromLanguage(&language).map_err(|_| language_message())?
        }
        None => OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| language_message())?,
    };

    let result = engine
        .RecognizeAsync(&bitmap)
        .and_then(|operation| operation.get())
        .map_err(|error| format!("Windows could not read the picture: {error}"))?;

    let width = bitmap.PixelWidth().unwrap_or(0) as f64;
    let height = bitmap.PixelHeight().unwrap_or(0) as f64;
    let mut lines = Vec::new();
    let mut all = String::new();
    let count = result.Lines().and_then(|value| value.Size()).unwrap_or(0);
    for index in 0..count {
        let Ok(line) = result.Lines().and_then(|value| value.GetAt(index)) else {
            continue;
        };
        let words = line.Words().and_then(|value| value.Size()).unwrap_or(0);
        let mut text = String::new();
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for w in 0..words {
            let Ok(word) = line.Words().and_then(|value| value.GetAt(w)) else {
                continue;
            };
            let Ok(rect) = word.BoundingRect() else {
                continue;
            };
            x0 = x0.min(rect.X as f64);
            y0 = y0.min(rect.Y as f64);
            x1 = x1.max((rect.X + rect.Width) as f64);
            y1 = y1.max((rect.Y + rect.Height) as f64);
            let word_text = word.Text().map(|value| value.to_string()).unwrap_or_default();
            if word_text.is_empty() {
                continue;
            }
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&word_text);
        }
        if text.is_empty() {
            continue;
        }
        all.push_str(&text);
        all.push('\n');
        lines.push(OcrLine {
            text,
            x: x0,
            y: y0,
            w: (x1 - x0).max(0.0),
            h: (y1 - y0).max(0.0),
        });
    }
    Ok(OcrText {
        text: all.trim_end().to_string(),
        lines,
        width,
        height,
    })
}

/// Whether Windows can read text in one of the user's languages.
pub fn ready() -> Result<(), String> {
    OcrEngine::TryCreateFromUserProfileLanguages()
        .map(|_| ())
        .map_err(|_| language_message())
}

fn language_message() -> String {
    "Windows does not offer that text-recognition language. Add it in Windows Settings, Time & language, Language & region."
        .into()
}
