//! J2.5 / J2.6: DLNA media servers.
//!
//! Three steps, each one only on the owner's click:
//! 1. `discover` sends one SSDP search (M-SEARCH, UPnP Device Architecture 1.1
//!    §1.3.2) and listens for 3 seconds;
//! 2. `description` fetches the server's description file (http/https only, at
//!    most 1 MB) and reads the ContentDirectory control address out of it;
//! 3. `browse` calls that service's `Browse` action (ContentDirectory:1 §2.7.4)
//!    and reads the DIDL-Lite answer (at most 4 MB).
//!
//! Safety: the XML is read by `roxmltree` with its default options, so a
//! document that carries a DOCTYPE (and with it an external entity) is refused
//! rather than expanded; only `http`/`https` addresses are fetched; a file only
//! plays from the server the owner picked.

use serde::Serialize;
use std::io::Read;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

pub const DESCRIPTION_LIMIT: usize = 1024 * 1024;
pub const BROWSE_LIMIT: usize = 4 * 1024 * 1024;
pub const PAGE: usize = 200;
/// J2.5: "listens for 3 seconds".
pub const SEARCH_SECONDS: u64 = 3;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FoundServer {
    pub name: String,
    pub description: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DlnaRow {
    /// The server's own object number.
    pub id: String,
    pub title: String,
    /// True for a container (a folder), false for an item (a file).
    pub container: bool,
    /// The item's own `res` address, when it has one it may play.
    pub url: Option<String>,
    /// Why there is no playable address, in plain words (empty when there is one).
    pub reason: String,
    pub size: u64,
    /// The file's MIME type, when the answer names one.
    pub mime: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DlnaListing {
    pub rows: Vec<DlnaRow>,
    pub total: u64,
    pub start: u64,
}

/// J2.6: in a test run only, `GOOSEPLAYER_TEST_DLNA_DESC` takes the place of
/// the search. A real run ignores it and writes one line to the log.
pub fn test_description(test_run: bool) -> Option<String> {
    let value = std::env::var("GOOSEPLAYER_TEST_DLNA_DESC").ok()?;
    let text = value.trim().to_string();
    if text.is_empty() {
        return None;
    }
    if !test_run {
        crate::paths::log(
            "dlna: GOOSEPLAYER_TEST_DLNA_DESC is set, but this is not a test run; ignored",
        );
        return None;
    }
    match checked_test_address(&text) {
        Ok(address) => Some(address),
        Err(reason) => {
            crate::paths::log(&format!(
                "dlna: GOOSEPLAYER_TEST_DLNA_DESC refused ({reason}); ignored"
            ));
            None
        }
    }
}

/// J2.6: the test address must be the loopback stand-in: plain http on
/// `127.0.0.1` or `[::1]` with a port, and no path beyond "/" — the same rule
/// the updater's test address keeps.
pub fn checked_test_address(text: &str) -> Result<String, String> {
    let url = url::Url::parse(text.trim()).map_err(|_| "not a link".to_string())?;
    if url.scheme() != "http" {
        return Err("http on the loopback only".into());
    }
    let host = url.host_str().unwrap_or_default();
    if !(host == "127.0.0.1" || host == "::1" || host == "[::1]") {
        return Err("the loopback only".into());
    }
    if url.port().is_none() {
        return Err("a port is needed".into());
    }
    if !(url.path() == "/" || url.path().is_empty()) || url.query().is_some() || url.fragment().is_some() {
        return Err("no path".into());
    }
    Ok(text.trim().trim_end_matches('/').to_string())
}

/// The address a description may come from: http or https, nothing else.
pub fn checked_description_url(text: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(text.trim())
        .map_err(|_| "That media server address is not a link.".to_string())?;
    match parsed.scheme() {
        "http" | "https" => Ok(parsed),
        _ => Err("A media server is reached over http or https only.".into()),
    }
}

/// Fetch a document with a hard byte cap. Over the cap is a refusal, not a
/// truncated read.
fn fetch_limited(client: &reqwest::blocking::Client, url: &str, limit: usize) -> Result<String, String> {
    let response = client
        .get(url)
        .send()
        .map_err(|error| {
            crate::paths::log_web("media server", error);
            "The media server did not answer."
        })?;
    if !response.status().is_success() {
        return Err(format!(
            "The media server answered {}.",
            response.status().as_u16()
        ));
    }
    let mut body = Vec::new();
    let mut reader = response.take(limit as u64 + 1);
    reader
        .read_to_end(&mut body)
        .map_err(|error| {
            crate::paths::log(&format!("media server: {error}"));
            "The media server's answer could not be read."
        })?;
    if body.len() > limit {
        return Err("The media server's answer is larger than GoosePlayer accepts.".into());
    }
    String::from_utf8(body)
        .map_err(|_| "The media server's answer is not text GoosePlayer can read.".to_string())
}

fn xml(text: &str) -> Result<roxmltree::Document<'_>, String> {
    // Default options: `allow_dtd` is false, so a DOCTYPE (and any external
    // entity inside it) is an error, never expanded.
    roxmltree::Document::parse(text)
        .map_err(|error| format!("The media server sent a file GoosePlayer cannot read: {error}"))
}

/// The first descendant whose local name matches, in document order.
fn first<'a, 'input>(node: roxmltree::Node<'a, 'input>, name: &str) -> Option<roxmltree::Node<'a, 'input>> {
    node.descendants().find(|child| child.has_tag_name(name))
}

fn text_of<'a, 'input>(node: roxmltree::Node<'a, 'input>) -> String {
    node.text().unwrap_or("").trim().to_string()
}

/// A parsed description: the name the owner sees, and the ContentDirectory
/// control address the browse call goes to.
#[derive(Clone, Debug, PartialEq)]
pub struct Description {
    pub name: String,
    pub control_url: String,
    pub host: String,
}

pub fn parse_description(text: &str, description_url: &url::Url) -> Result<Description, String> {
    let document = xml(text)?;
    let root = document.root_element();
    if !root.has_tag_name("root") {
        return Err("That address is not a media server's description.".into());
    }
    let name = first(root, "friendlyName")
        .map(text_of)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| "The media server has no name.".to_string())?;
    let services = root.descendants().filter(|node| node.has_tag_name("service"));
    let mut control: Option<String> = None;
    for service in services {
        let service_type = first(service, "serviceType").map(text_of).unwrap_or_default();
        if !service_type.contains("ContentDirectory:") {
            continue;
        }
        let raw = first(service, "controlURL").map(text_of).unwrap_or_default();
        if raw.is_empty() {
            continue;
        }
        let resolved = description_url
            .join(raw.trim())
            .map_err(|_| "The media server's control address is not usable.".to_string())?;
        if resolved.scheme() != "http" && resolved.scheme() != "https" {
            return Err("A media server is reached over http or https only.".into());
        }
        control = Some(resolved.to_string());
        break;
    }
    let control_url =
        control.ok_or_else(|| "That media server has no content directory.".to_string())?;
    let host = description_url
        .host_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    Ok(Description {
        name,
        control_url,
        host,
    })
}

/// J2.6: only `http`/`https`, and only to the computer the owner picked.
pub fn checked_media_url(url: &str, server_host: &str) -> Result<String, String> {
    let parsed = url::Url::parse(url.trim())
        .map_err(|_| "That file's address is not a link.".to_string())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("A media server's file is opened over http or https only.".into());
    }
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    if host != server_host.to_ascii_lowercase() {
        return Err("That address names another computer, so GoosePlayer will not open it.".into());
    }
    Ok(parsed.to_string())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The SOAP envelope of one Browse call (CDS §2.7.4 arguments).
pub fn browse_envelope(object_id: &str, start: u64, count: u64) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\" \
soap:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
<soap:Body><u:Browse xmlns:u=\"urn:schemas-upnp-org:service:ContentDirectory:1\">\
<ObjectID>{}</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag>\
<Filter>*</Filter><StartingIndex>{start}</StartingIndex>\
<RequestedCount>{count}</RequestedCount><SortCriteria></SortCriteria>\
</u:Browse></soap:Body></soap:Envelope>",
        escape(object_id)
    )
}

/// Read a Browse answer: the `Result` text holds a DIDL-Lite document.
pub fn parse_browse(answer: &str, server_host: &str) -> Result<DlnaListing, String> {
    let envelope = xml(answer)?;
    let result_node = envelope
        .descendants()
        .find(|node| node.has_tag_name("Result"))
        .ok_or_else(|| "The media server's answer has no content.".to_string())?;
    let didl = result_node.text().unwrap_or("").trim().to_string();
    if didl.is_empty() {
        return Ok(DlnaListing {
            rows: Vec::new(),
            total: 0,
            start: 0,
        });
    }
    let document = xml(&didl)?;
    let mut rows = Vec::new();
    for node in document.descendants() {
        if node.has_tag_name("container") {
            let title = first(node, "title").map(text_of).unwrap_or_default();
            rows.push(DlnaRow {
                id: node.attribute("id").unwrap_or_default().to_string(),
                title: clip(&title),
                container: true,
                url: None,
                reason: String::new(),
                size: 0,
                mime: String::new(),
            });
        } else if node.has_tag_name("item") {
            let title = first(node, "title").map(text_of).unwrap_or_default();
            let res = node.descendants().find(|child| child.has_tag_name("res"));
            let raw_url = res.map(|node| node.text().unwrap_or("").trim().to_string());
            let mime = res
                .and_then(|node| node.attribute("protocolInfo"))
                .and_then(|info| info.split(':').nth(2))
                .unwrap_or("")
                .to_string();
            let size = res
                .and_then(|node| node.attribute("size"))
                .and_then(|text| text.parse::<u64>().ok())
                .unwrap_or(0);
            // An item whose address is not on the picked server keeps its row
            // (the owner sees it) but carries no address, so it cannot play.
            let (url, reason) = match raw_url {
                Some(text) => match checked_media_url(&text, server_host) {
                    Ok(url) => (Some(url), String::new()),
                    Err(error) => (None, error),
                },
                None => (None, "That item has no address on the server.".to_string()),
            };
            rows.push(DlnaRow {
                id: node.attribute("id").unwrap_or_default().to_string(),
                title: clip(&title),
                container: false,
                url,
                reason,
                size,
                mime,
            });
        }
    }
    let total = envelope
        .descendants()
        .find(|node| node.has_tag_name("TotalMatches"))
        .and_then(|node| node.text())
        .and_then(|text| text.trim().parse::<u64>().ok())
        .unwrap_or(rows.len() as u64);
    Ok(DlnaListing {
        rows,
        total,
        start: 0,
    })
}

/// J2.6: a title is outside text, at most 200 characters.
pub fn clip(text: &str) -> String {
    text.chars().take(200).collect()
}

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("GoosePlayer/0.1 UPnP/1.1 DLNADOC/1.50")
        .build()
        .map_err(|error| format!("The network client could not start: {error}"))
}

/// Fetch and read one server's description.
pub fn open_description(address: &str) -> Result<Description, String> {
    let url = checked_description_url(address)?;
    let text = fetch_limited(&client()?, url.as_str(), DESCRIPTION_LIMIT)?;
    parse_description(&text, &url)
}

/// One SSDP search for media servers, then a description fetch for each answer.
///
/// J2.6: nothing sends this without the owner's click.
pub fn discover(seconds: u64) -> Result<Vec<FoundServer>, String> {
    let socket = UdpSocket::bind("0.0.0.0:0")
        .map_err(|error| format!("The search could not start: {error}"))?;
    socket
        .set_read_timeout(Some(Duration::from_millis(250)))
        .map_err(|error| format!("The search could not start: {error}"))?;
    let target: SocketAddr = "239.255.255.250:1900".parse().expect("the SSDP address");
    let request = format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: {}\r\nST: urn:schemas-upnp-org:device:MediaServer:1\r\nUSER-AGENT: Windows/10 UPnP/1.1 GoosePlayer/0.1\r\n\r\n",
        seconds.clamp(1, 5)
    );
    socket
        .send_to(request.as_bytes(), target)
        .map_err(|error| format!("The search could not start: {error}"))?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut locations: Vec<String> = Vec::new();
    let mut buffer = [0u8; 4096];
    while Instant::now() < deadline {
        let Ok((size, _from)) = socket.recv_from(&mut buffer) else {
            continue;
        };
        let text = String::from_utf8_lossy(&buffer[..size]);
        for line in text.lines() {
            let trimmed = line.trim_end_matches('\r');
            let lower = trimmed.to_ascii_lowercase();
            if let Some(index) = lower.find("location:") {
                if index == 0 {
                    let value = trimmed[9..].trim();
                    if !value.is_empty() && !locations.iter().any(|kept| kept == value) {
                        locations.push(value.to_string());
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    for location in locations {
        if let Ok(description) = open_description(&location) {
            if !out.iter().any(|found: &FoundServer| found.description == location) {
                out.push(FoundServer {
                    name: description.name,
                    description: location,
                });
            }
        }
    }
    Ok(out)
}

/// Browse one container on one server.
pub fn browse(control_url: &str, server_host: &str, object_id: &str, start: u64, count: u64) -> Result<DlnaListing, String> {
    let client = client()?;
    let body = browse_envelope(object_id, start, count);
    let response = client
        .post(control_url)
        .header(
            "SOAPACTION",
            "\"urn:schemas-upnp-org:service:ContentDirectory:1#Browse\"",
        )
        .header("Content-Type", "text/xml; charset=\"utf-8\"")
        .body(body)
        .send()
        .map_err(|error| {
            crate::paths::log_web("media server", error);
            "The media server did not answer."
        })?;
    if !response.status().is_success() {
        return Err(format!(
            "The media server answered {}.",
            response.status().as_u16()
        ));
    }
    let mut bytes = Vec::new();
    let mut reader = response.take(BROWSE_LIMIT as u64 + 1);
    reader
        .read_to_end(&mut bytes)
        .map_err(|error| {
            crate::paths::log(&format!("media server: {error}"));
            "The media server's answer could not be read."
        })?;
    if bytes.len() > BROWSE_LIMIT {
        return Err("The media server's answer is larger than GoosePlayer accepts.".into());
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| "The media server's answer is not text GoosePlayer can read.".to_string())?;
    parse_browse(&text, server_host)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESCRIPTION: &str = r#"<?xml version="1.0"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  <specVersion><major>1</major><minor>0</minor></specVersion>
  <device>
    <deviceType>urn:schemas-upnp-org:device:MediaServer:1</deviceType>
    <friendlyName>Living room library</friendlyName>
    <manufacturer>Example</manufacturer>
    <modelName>MS-1</modelName>
    <serviceList>
      <service>
        <serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType>
        <serviceId>urn:upnp-org:serviceId:ContentDirectory</serviceId>
        <SCPDURL>/cds.xml</SCPDURL>
        <controlURL>/ctl/cds</controlURL>
        <eventSubURL>/evt/cds</eventSubURL>
      </service>
    </serviceList>
  </device>
</root>"#;

    fn base() -> url::Url {
        url::Url::parse("http://127.0.0.1:8099/desc.xml").unwrap()
    }

    #[test]
    fn a_description_gives_the_name_and_the_control_address() {
        let parsed = parse_description(DESCRIPTION, &base()).unwrap();
        assert_eq!(parsed.name, "Living room library");
        assert_eq!(parsed.control_url, "http://127.0.0.1:8099/ctl/cds");
        assert_eq!(parsed.host, "127.0.0.1");
    }

    #[test]
    fn a_description_with_an_external_entity_is_refused() {
        let hostile = r#"<?xml version="1.0"?>
<!DOCTYPE root [ <!ENTITY xxe SYSTEM "file:///C:/Windows/win.ini"> ]>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  <device><friendlyName>&xxe;</friendlyName></device>
</root>"#;
        let error = parse_description(hostile, &base()).unwrap_err();
        assert!(
            error.contains("cannot read"),
            "the parser must refuse the document, got {error}"
        );
    }

    #[test]
    fn only_http_and_https_are_fetched() {
        assert!(checked_description_url("http://127.0.0.1:1/desc.xml").is_ok());
        assert!(checked_description_url("https://example.com/desc.xml").is_ok());
        let error = checked_description_url("file:///C:/Windows/win.ini").unwrap_err();
        assert!(error.contains("http or https"), "{error}");
        assert!(checked_description_url("not a link").is_err());
    }

    #[test]
    fn a_file_from_another_computer_is_refused() {
        assert!(checked_media_url("http://127.0.0.1:8099/clip.mp4", "127.0.0.1").is_ok());
        let error = checked_media_url("http://other-pc:8099/clip.mp4", "127.0.0.1").unwrap_err();
        assert!(error.contains("another computer"), "{error}");
        assert!(checked_media_url("file:///C:/clip.mp4", "127.0.0.1").is_err());
    }

    const BROWSE: &str = r#"<?xml version="1.0"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
 <s:Body>
  <u:BrowseResponse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1">
   <Result>&lt;DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/"&gt;
     &lt;container id="2" parentID="0" restricted="1" childCount="2"&gt;&lt;dc:title&gt;Films&lt;/dc:title&gt;&lt;upnp:class&gt;object.container&lt;/upnp:class&gt;&lt;/container&gt;
     &lt;item id="3" parentID="0" restricted="1"&gt;&lt;dc:title&gt;A clip&lt;/dc:title&gt;&lt;upnp:class&gt;object.item.videoItem&lt;/upnp:class&gt;&lt;res protocolInfo="http-get:*:video/mp4:*" size="4096"&gt;http://127.0.0.1:8099/clip.mp4&lt;/res&gt;&lt;/item&gt;
     &lt;item id="4" parentID="0" restricted="1"&gt;&lt;dc:title&gt;Elsewhere&lt;/dc:title&gt;&lt;upnp:class&gt;object.item.videoItem&lt;/upnp:class&gt;&lt;res protocolInfo="http-get:*:video/mp4:*"&gt;http://other-pc:8099/clip.mp4&lt;/res&gt;&lt;/item&gt;
   &lt;/DIDL-Lite&gt;</Result>
   <NumberReturned>3</NumberReturned>
   <TotalMatches>3</TotalMatches>
   <UpdateID>1</UpdateID>
  </u:BrowseResponse>
 </s:Body>
</s:Envelope>"#;

    #[test]
    fn a_browse_answer_gives_folders_and_files_in_order() {
        let listing = parse_browse(BROWSE, "127.0.0.1").unwrap();
        assert_eq!(listing.rows.len(), 3);
        assert_eq!(listing.rows[0].title, "Films");
        assert!(listing.rows[0].container);
        assert_eq!(listing.rows[0].id, "2");
        assert_eq!(listing.rows[1].title, "A clip");
        assert_eq!(listing.rows[1].url.as_deref(), Some("http://127.0.0.1:8099/clip.mp4"));
        assert_eq!(listing.rows[1].size, 4096);
        assert_eq!(listing.rows[1].mime, "video/mp4");
        assert_eq!(listing.total, 3);
        assert_eq!(
            listing.rows[2].url, None,
            "an address on another computer is not carried"
        );
        assert!(
            listing.rows[2].reason.contains("another computer"),
            "the row says why: {}",
            listing.rows[2].reason
        );
    }

    #[test]
    fn a_title_is_text_and_at_most_two_hundred_characters() {
        let long = "x".repeat(400);
        assert_eq!(clip(&long).chars().count(), 200);
        assert_eq!(clip("<b>bold</b>"), "<b>bold</b>");
    }

    #[test]
    fn the_browse_request_carries_the_arguments_of_the_document() {
        let body = browse_envelope("7", 200, 200);
        assert!(body.contains("<ObjectID>7</ObjectID>"));
        assert!(body.contains("<BrowseFlag>BrowseDirectChildren</BrowseFlag>"));
        assert!(body.contains("<StartingIndex>200</StartingIndex>"));
        assert!(body.contains("<RequestedCount>200</RequestedCount>"));
        assert!(body.contains("ContentDirectory:1"));
    }

    #[test]
    fn a_test_address_is_plain_http_on_the_loopback_with_a_port() {
        assert_eq!(
            checked_test_address("http://127.0.0.1:8099").unwrap(),
            "http://127.0.0.1:8099"
        );
        assert_eq!(
            checked_test_address("http://[::1]:8099/").unwrap(),
            "http://[::1]:8099"
        );
        assert!(checked_test_address("https://127.0.0.1:8099").is_err());
        assert!(checked_test_address("http://example.com:8099").is_err());
        assert!(checked_test_address("http://192.168.1.9:8099").is_err());
        assert!(checked_test_address("http://127.0.0.1").is_err(), "a port is required");
        assert!(checked_test_address("http://127.0.0.1:8099/desc.xml").is_err());
        assert!(checked_test_address("not a link").is_err());
    }

    #[test]
    fn the_test_address_is_ignored_in_a_real_run() {
        // The function reads the environment; this test owns the variable.
        std::env::set_var("GOOSEPLAYER_TEST_DLNA_DESC", "http://127.0.0.1:1/desc.xml");
        assert_eq!(
            test_description(false),
            None,
            "a real run never takes the test address"
        );
        assert_eq!(
            test_description(true),
            None,
            "a test run refuses a path on the test address too"
        );
        std::env::set_var("GOOSEPLAYER_TEST_DLNA_DESC", "http://127.0.0.1:1");
        assert_eq!(
            test_description(true),
            Some("http://127.0.0.1:1".to_string()),
            "a test run may take a loopback address"
        );
        std::env::remove_var("GOOSEPLAYER_TEST_DLNA_DESC");
    }
}
