use serde::Serialize;
use std::io::Read;
use std::time::Duration;
use url::Url;

/// A playlist is read into memory with this cap, counted while reading.
pub const MAX_PLAYLIST_BYTES: u64 = 4_000_000;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistEntry {
    pub name: String,
    pub url: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", tag = "kind", rename_all_fields = "camelCase")]
pub enum LinkResolution {
    Stream { url: String },
    Playlist { url: Option<String>, entries: Vec<PlaylistEntry>, skipped: usize },
}

#[derive(Debug, PartialEq)]
pub struct PlaylistParse {
    pub is_hls: bool,
    pub entries: Vec<PlaylistEntry>,
    pub skipped: usize,
}

pub fn is_stream_url(value: &str) -> bool {
    let lower = value.trim().to_lowercase();
    ["http://", "https://", "rtsp://", "rtsps://", "rtmp://", "rtmps://", "mms://", "udp://", "tcp://"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
}

pub fn clean_input(input: &str) -> String {
    input
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '<' || c == '>')
        .trim()
        .to_string()
}

fn looks_like_windows_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 3 && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/')
}

pub fn classify(input: &str) -> Result<Url, String> {
    let text = clean_input(input);
    if text.is_empty() {
        return Err("Paste a link first.".into());
    }
    if looks_like_windows_path(&text) {
        return Url::from_file_path(&text)
            .map_err(|_| "That path could not be read.".to_string());
    }
    if text.starts_with("\\\\") {
        return Url::from_file_path(&text)
            .map_err(|_| "That path could not be read.".to_string());
    }
    let url = Url::parse(&text).map_err(|_| {
        "That does not look like a file, a web link or a stream.".to_string()
    })?;
    match url.scheme() {
        "http" | "https" | "rtsp" | "rtsps" | "rtmp" | "rtmps" | "udp" | "mms" | "mmsh"
        | "file" => Ok(url),
        other => Err(format!("GoosePlayer cannot open \u{201c}{other}\u{201d} links.")),
    }
}

pub fn is_network(url: &Url) -> bool {
    !matches!(url.scheme(), "file")
}

pub fn looks_like_playlist_url(url: &Url) -> bool {
    let path = url.path().to_lowercase();
    path.ends_with(".m3u") || path.ends_with(".m3u8")
}

fn hls_has_any_tag(text: &str) -> bool {
    text.lines()
        .any(|line| line.trim_start().starts_with("#EXT-X-"))
}

/// A real HLS manifest needs segment timing or a variant stream. One made-up
/// `#EXT-X-` line is not enough to skip the entry filter.
fn hls_has_real_tags(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("#EXT-X-TARGETDURATION") || line.starts_with("#EXT-X-STREAM-INF")
    })
}

/// Parse an M3U/M3U8/PLS document. HLS manifests are streams, not station lists.
pub fn parse_playlist(text: &str, base: Option<&Url>) -> PlaylistParse {
    parse_playlist_with(text, base, true)
}

fn parse_playlist_with(text: &str, base: Option<&Url>, detect_hls: bool) -> PlaylistParse {
    let trimmed = text.trim_start_matches('\u{feff}');
    let is_hls = detect_hls && hls_has_any_tag(trimmed);

    if trimmed
        .trim_start()
        .to_lowercase()
        .starts_with("[playlist]")
    {
        let mut entries = Vec::new();
        let mut skipped = 0usize;
        let remote = base.map(is_network).unwrap_or(false);
        let mut files: Vec<(usize, String)> = Vec::new();
        let mut titles: Vec<(usize, String)> = Vec::new();
        for line in trimmed.lines() {
            let line = line.trim();
            let Some((key, value)) = line.split_once('=') else { continue };
            let key = key.trim().to_lowercase();
            let value = value.trim();
            if let Some(index) = key.strip_prefix("file").and_then(|n| n.parse::<usize>().ok()) {
                files.push((index, value.to_string()));
            }
            if let Some(index) = key.strip_prefix("title").and_then(|n| n.parse::<usize>().ok()) {
                titles.push((index, value.to_string()));
            }
        }
        for (index, raw) in files {
            let name = titles
                .iter()
                .find(|(i, _)| *i == index)
                .map(|(_, t)| t.clone())
                .unwrap_or_else(|| raw.clone());
            if let Some(url) = allowed_entry(base, &raw, remote) {
                entries.push(PlaylistEntry { name, url });
            } else {
                skipped += 1;
            }
        }
        return PlaylistParse { is_hls: false, entries, skipped };
    }

    if is_hls {
        return PlaylistParse { is_hls: true, entries: Vec::new(), skipped: 0 };
    }

    let mut entries = Vec::new();
    let mut skipped = 0usize;
    let remote = base.map(is_network).unwrap_or(false);
    let mut pending_name: Option<String> = None;
    for line in trimmed.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            if let Some(info) = line.strip_prefix("#EXTINF:") {
                let title = info.split_once(',').map(|(_, t)| t.trim()).unwrap_or("");
                pending_name = Some(if title.is_empty() {
                    String::new()
                } else {
                    title.to_string()
                });
            }
            continue;
        }
        let Some(url) = allowed_entry(base, line, remote) else {
            skipped += 1;
            continue;
        };
        let name = pending_name
            .take()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| url.clone());
        entries.push(PlaylistEntry { name, url });
    }
    PlaylistParse { is_hls: false, entries, skipped }
}

fn allowed_scheme(url: &Url) -> bool {
    matches!(
        url.scheme(),
        "http" | "https" | "rtsp" | "rtsps" | "rtmp" | "rtmps" | "mms"
    )
}

/// `\\host\share\x` and `//host/share/x` name another computer; opening one
/// makes Windows offer the user's sign-in data over SMB. Windows reads `/` and
/// `\` alike, so the mixed forms `/\host` and `\/host` are shares too.
fn is_share_path(item: &str) -> bool {
    let bytes = item.as_bytes();
    bytes.len() >= 2
        && (bytes[0] == b'\\' || bytes[0] == b'/')
        && (bytes[1] == b'\\' || bytes[1] == b'/')
}

fn file_url_is_local(url: &Url) -> bool {
    match url.host_str() {
        None | Some("") | Some("localhost") => true,
        Some(_) => false,
    }
}

/// The scheme part of a URL-like entry. A bare Windows drive path (`C:\`)
/// is not a scheme; it is handled before this is called.
fn scheme_of(item: &str) -> Option<&str> {
    if let Some(index) = item.find("://") {
        return Some(&item[..index]);
    }
    let (head, rest) = item.split_once(':')?;
    if head.is_empty() || head.len() == 1 {
        return None;
    }
    let valid = head
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !valid || rest.starts_with('\\') || rest.starts_with('/') {
        return None;
    }
    Some(head)
}

/// Resolve one playlist line and keep only what mpv may open: stream schemes
/// always; plain local files only when the playlist itself is local.
fn allowed_entry(base: Option<&Url>, item: &str, remote: bool) -> Option<String> {
    let item = item.trim();
    if item.is_empty() {
        return None;
    }
    if is_share_path(item) {
        return None;
    }
    if looks_like_windows_path(item) {
        return if remote { None } else { Some(item.to_string()) };
    }
    if scheme_of(item).is_some() {
        // An entry that looks like a URL is never treated as a bare file name,
        // even when the URL parser refuses it (`lavfi://x=y`).
        let url = Url::parse(item).ok()?;
        if url.scheme() == "file" {
            if remote || !file_url_is_local(&url) {
                return None;
            }
            return url.to_file_path().ok().map(|path| path.to_string_lossy().to_string());
        }
        return if allowed_scheme(&url) {
            Some(url.to_string())
        } else {
            None
        };
    }
    let base = base?;
    if is_network(base) {
        return base.join(item).ok().map(|url| url.to_string());
    }
    // A local list: join as a filesystem path, so `#` and `%` in a file name
    // stay literal instead of becoming a URL fragment or an escape.
    let base_path = base.to_file_path().ok()?;
    let folder = base_path.parent()?;
    Some(folder.join(item).to_string_lossy().to_string())
}

/// A local playlist keeps mpv's own reader away from it unless it is a real
/// HLS manifest whose every URI is allowed. Everything else is a station list
/// whose entries are filtered here.
fn local_playlist_resolution(
    text: &str,
    path: &std::path::Path,
) -> Result<LinkResolution, String> {
    // A local file that is a stream list is refused: the engine guard for
    // local files (`access-references=no`) keeps its segments from being read,
    // so it cannot play; it gets its own message instead of "This file cannot
    // be played".
    if hls_has_real_tags(text) {
        return Err("Stream lists saved as a file are not supported yet.".into());
    }
    let base = Url::from_file_path(path).ok();
    let parsed = parse_playlist_with(text, base.as_ref(), false);
    if parsed.entries.is_empty() {
        return Err("That playlist has no playable entries.".into());
    }
    Ok(LinkResolution::Playlist {
        url: Some(path.to_string_lossy().to_string()),
        entries: parsed.entries,
        skipped: parsed.skipped,
    })
}

fn read_limited<R: Read>(reader: R) -> Result<String, String> {
    let mut buffer = Vec::new();
    reader
        .take(MAX_PLAYLIST_BYTES + 1)
        .read_to_end(&mut buffer)
        .map_err(|e| {
            crate::paths::log(&format!("link: {e}"));
            "Could not read that playlist. Check the link and the connection."
        })?;
    if buffer.len() as u64 > MAX_PLAYLIST_BYTES {
        return Err("That playlist is too large.".into());
    }
    Ok(String::from_utf8_lossy(&buffer).to_string())
}

fn fetch_text(url: &str) -> Result<String, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent("GoosePlayer/0.1")
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(url)
        .send()
        .map_err(|e| {
            crate::paths::log_web("link", e);
            "Could not reach that link. Check the link and the connection."
        })?;
    if !response.status().is_success() {
        return Err(format!("The server answered {}.", response.status()));
    }
    read_limited(response)
}

/// Turn whatever the user pasted into something mpv can open, or a station list.
pub fn resolve(input: &str) -> Result<LinkResolution, String> {
    let url = classify(input)?;
    match url.scheme() {
        "file" => {
            let path = url
                .to_file_path()
                .map_err(|_| "That path could not be read.".to_string())?;
            if crate::library::is_playlist(&path) {
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("Could not read that playlist: {e}"))?;
                local_playlist_resolution(&text, &path)
            } else {
                Ok(LinkResolution::Stream {
                    url: path.to_string_lossy().to_string(),
                })
            }
        }
        _ => {
            if looks_like_playlist_url(&url) {
                // Read it here first: a list we cannot read, or one that is too
                // large, must not reach mpv as if it were a stream.
                let text = fetch_text(url.as_str())?;
                let parsed = parse_playlist(&text, Some(&url));
                if parsed.is_hls {
                    Ok(LinkResolution::Stream {
                        url: url.to_string(),
                    })
                } else if parsed.entries.is_empty() {
                    Err("That playlist has no playable entries.".into())
                } else {
                    Ok(LinkResolution::Playlist {
                        url: Some(url.to_string()),
                        entries: parsed.entries,
                        skipped: parsed.skipped,
                    })
                }
            } else {
                Ok(LinkResolution::Stream {
                    url: url.to_string(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_input_strips_quotes_and_space() {
        assert_eq!(clean_input("  \"http://a/b.m3u\" \n"), "http://a/b.m3u");
    }

    #[test]
    fn classify_accepts_the_supported_schemes() {
        assert_eq!(classify("https://example.com/live.m3u8").unwrap().scheme(), "https");
        assert_eq!(classify("rtsp://camera/stream").unwrap().scheme(), "rtsp");
        assert_eq!(classify(r"C:\Media\film.mkv").unwrap().scheme(), "file");
        assert!(classify("example.com/no-scheme").is_err());
        assert!(classify("ftp://example.com/file").is_err());
    }

    #[test]
    fn simple_m3u_entries_get_names_and_absolute_urls() {
        let base = Url::parse("http://radio.example/list/radio.m3u").unwrap();
        let text = "#EXTM3U\n#EXTINF:-1,Radio One\none.mp3\n#EXTINF:-1 tvg-name=\"x\",Radio Two\nhttp://other.example/two\n";
        let parsed = parse_playlist(text, Some(&base));
        assert!(!parsed.is_hls);
        assert_eq!(parsed.entries.len(), 2);
        assert_eq!(parsed.entries[0].name, "Radio One");
        assert_eq!(parsed.entries[0].url, "http://radio.example/list/one.mp3");
        assert_eq!(parsed.entries[1].url, "http://other.example/two");
    }

    #[test]
    fn hls_manifests_stay_streams() {
        let base = Url::parse("https://example.com/live/index.m3u8").unwrap();
        let text = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\nseg1.ts\n";
        let parsed = parse_playlist(text, Some(&base));
        assert!(parsed.is_hls);
        assert!(parsed.entries.is_empty());
    }

    #[test]
    fn pls_lists_are_read_too() {
        let base = Url::parse("http://radio.example/station.pls").unwrap();
        let text = "[playlist]\nNumberOfEntries=1\nFile1=http://radio.example/stream\nTitle1=Jazz\n";
        let parsed = parse_playlist(text, Some(&base));
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].name, "Jazz");
    }

    #[test]
    fn entries_without_a_base_are_skipped() {
        let parsed = parse_playlist("#EXTM3U\nrelative.mp3\nhttp://absolute/ok.mp3\n", None);
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].url, "http://absolute/ok.mp3");
    }

    #[test]
    fn network_playlists_keep_only_stream_schemes() {
        let base = Url::parse("http://radio.example/list.m3u").unwrap();
        let text = "#EXTM3U\nhttp://ok.example/a.mp4\nfile://attacker/share/b.mkv\nlavfi://x\nedl://c\nrtsp://camera/s\n";
        let parsed = parse_playlist(text, Some(&base));
        assert_eq!(parsed.entries.len(), 2);
        assert_eq!(parsed.entries[0].url, "http://ok.example/a.mp4");
        assert_eq!(parsed.entries[1].url, "rtsp://camera/s");
        assert_eq!(parsed.skipped, 3);
    }

    #[test]
    fn local_playlists_turn_file_urls_into_paths_and_keep_streams() {
        let base = Url::from_file_path(r"C:\Media\list.m3u").unwrap();
        let text = "#EXTM3U\nC:\\Media\\a.mp4\nhttp://radio.example/b.mp3\nlavfi://bad\n";
        let parsed = parse_playlist(text, Some(&base));
        assert_eq!(parsed.entries.len(), 2);
        assert_eq!(parsed.entries[0].url, r"C:\Media\a.mp4");
        assert_eq!(parsed.entries[1].url, "http://radio.example/b.mp3");
        assert_eq!(parsed.skipped, 1);
    }

    #[test]
    fn local_playlists_refuse_unsafe_schemes_even_when_the_url_is_odd() {
        let base = Url::from_file_path(r"C:\Media\list.m3u").unwrap();
        let text = "#EXTM3U\nlavfi://color=c=black:s=64x64\nav://lavfi:anullsrc\nedl://C:/Windows/win.ini,0,1\nmemory://hello\nC:\\Media\\good.mp4\n";
        let parsed = parse_playlist(text, Some(&base));
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].url, r"C:\Media\good.mp4");
        assert_eq!(parsed.skipped, 4);
    }

    #[test]
    fn local_playlists_refuse_entries_that_name_another_computer() {
        let base = Url::from_file_path(r"C:\Media\list.m3u").unwrap();
        let text = "#EXTM3U\nfile://evil-host/share/a.mp4\n\\\\evil-host\\share\\b.mp4\n//evil-host/share/c.mp4\nC:\\Media\\good.mp4\n";
        let parsed = parse_playlist(text, Some(&base));
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].url, r"C:\Media\good.mp4");
        assert_eq!(parsed.skipped, 3);
    }

    #[test]
    fn a_local_list_with_one_fake_hls_tag_is_still_filtered() {
        let text = "#EXTM3U\n#EXT-X-MADE-UP:1\n\\\\evil-host\\share\\a.mp4\nC:\\Media\\good.mp4\n";
        let result = local_playlist_resolution(text, std::path::Path::new(r"C:\Media\list.m3u")).unwrap();
        match result {
            LinkResolution::Playlist { entries, skipped, .. } => {
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].url, r"C:\Media\good.mp4");
                assert_eq!(skipped, 1);
            }
            other => panic!("a fake HLS tag must stay a list, got {other:?}"),
        }
    }

    #[test]
    fn a_local_hls_manifest_with_a_share_segment_is_refused() {
        let text = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\n\\\\evil-host\\share\\x.ts\n";
        let result = local_playlist_resolution(text, std::path::Path::new(r"C:\Media\list.m3u8"));
        assert_eq!(
            result.unwrap_err(),
            "Stream lists saved as a file are not supported yet."
        );
    }

    #[test]
    fn a_local_stream_list_is_refused_with_its_own_message() {
        let text = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nseg1.ts\n#EXTINF:6,\nseg2.ts\n";
        let result = local_playlist_resolution(text, std::path::Path::new(r"C:\Media\list.m3u8"));
        assert_eq!(
            result.unwrap_err(),
            "Stream lists saved as a file are not supported yet."
        );
    }

    #[test]
    fn mixed_slash_share_entries_are_refused_locally() {
        let base = Url::from_file_path(r"C:\Media\list.m3u").unwrap();
        let text = "#EXTM3U\n/\\evil-host\\share\\a.mp4\n\\/evil-host/share/b.mp4\nC:\\Media\\good.mp4\n";
        let parsed = parse_playlist(text, Some(&base));
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].url, r"C:\Media\good.mp4");
        assert_eq!(parsed.skipped, 2);
    }

    #[test]
    fn local_playlists_join_relative_names_as_paths() {
        let base = Url::from_file_path(r"C:\Media\list.m3u").unwrap();
        let text = "#EXTM3U\nEpisode #1.mkv\n100% proof.mp4\nsub folder\\clip.mkv\n";
        let parsed = parse_playlist(text, Some(&base));
        assert_eq!(parsed.entries.len(), 3);
        assert_eq!(parsed.entries[0].url, r"C:\Media\Episode #1.mkv");
        assert_eq!(parsed.entries[1].url, r"C:\Media\100% proof.mp4");
        assert_eq!(parsed.entries[2].url, r"C:\Media\sub folder\clip.mkv");
    }

    #[test]
    fn remote_playlists_skip_windows_paths_and_local_file_urls() {
        let base = Url::parse("http://list.example/playlist.m3u").unwrap();
        let text = "#EXTM3U\nC:\\Windows\\win.ini\nfile:///C:/Windows/win.ini\nfile://localhost/C:/x.mp4\nhttp://ok.example/a.mp4\n";
        let parsed = parse_playlist(text, Some(&base));
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].url, "http://ok.example/a.mp4");
        assert_eq!(parsed.skipped, 3);
    }

    #[test]
    fn pls_lists_count_skipped_entries() {
        let base = Url::parse("http://radio.example/station.pls").unwrap();
        let text = "[playlist]\nNumberOfEntries=3\nFile1=http://radio.example/stream\nFile2=C:\\Windows\\win.ini\nFile3=lavfi://bad\nTitle1=Jazz\n";
        let parsed = parse_playlist(text, Some(&base));
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.skipped, 2);
    }

    #[test]
    fn a_playlist_is_read_with_a_four_megabyte_cap() {
        let big = vec![b'x'; MAX_PLAYLIST_BYTES as usize + 1];
        assert_eq!(
            read_limited(std::io::Cursor::new(big)).unwrap_err(),
            "That playlist is too large."
        );
        let fits = vec![b'x'; MAX_PLAYLIST_BYTES as usize];
        assert_eq!(read_limited(std::io::Cursor::new(fits)).unwrap().len(), MAX_PLAYLIST_BYTES as usize);
    }

    #[test]
    fn fetch_text_refuses_a_body_over_the_cap() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 1024];
                let _ = stream.read(&mut request);
                let body_len = MAX_PLAYLIST_BYTES as usize + 16;
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {body_len}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(header.as_bytes());
                let body = vec![b'x'; body_len];
                let _ = stream.write_all(&body);
            }
        });
        let result = fetch_text(&format!("http://127.0.0.1:{port}/list.m3u"));
        assert_eq!(result.unwrap_err(), "That playlist is too large.");
        server.join().unwrap();
    }

    #[test]
    fn classify_refuses_lavfi_and_edl_links() {
        assert!(classify("lavfi://color=c=black:s=64x64").is_err());
        assert!(classify("edl://C:/Windows/win.ini,0,1").is_err());
    }

    #[test]
    fn classify_keeps_a_local_file_url() {
        let url = classify("file:///C:/Windows/win.ini").unwrap();
        assert_eq!(url.scheme(), "file");
        assert!(file_url_is_local(&url));
        assert!(!file_url_is_local(&Url::parse("file://evil-host/share/x.mp4").unwrap()));
    }

    #[test]
    fn stream_links_pass_through() {
        match resolve("https://example.com/movie.mp4").unwrap() {
            LinkResolution::Stream { url } => assert_eq!(url, "https://example.com/movie.mp4"),
            other => panic!("unexpected {other:?}"),
        }
    }
}
