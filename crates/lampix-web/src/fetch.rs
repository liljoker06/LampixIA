//! [`Web::fetch`]: one page over plain HTTP, turned into text for the model.

use std::time::Duration;

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};
use reqwest::header::{ACCEPT, CONTENT_TYPE, LOCATION};
use url::Url;

use crate::{
    DEFAULT_MAX_CHARS, Error, FetchOptions, MAX_REDIRECTS, Page, Result, Web, engines::is_bot_check, extract, guard,
};

const ACCEPT_PAGES: &str =
    "text/html,application/xhtml+xml,text/plain;q=0.9,text/markdown;q=0.9,application/json;q=0.8,*/*;q=0.5";

impl Web {
    /// Reads a page: downloads it with plain HTTP (at most [`MAX_BODY_BYTES`], within
    /// 20 seconds, following up to [`MAX_REDIRECTS`] redirects), keeps the main
    /// content of HTML pages as light Markdown, and returns text files as they are.
    ///
    /// Only public internet addresses are reached: a URL, redirect or DNS answer
    /// pointing at this computer, the local network or another private range fails
    /// with [`Error::Blocked`]. PDF, images and other binary files fail with
    /// [`Error::Unsupported`]. A URL without a scheme (`example.com/page`) is read
    /// as `https://`.
    ///
    /// [`MAX_BODY_BYTES`]: crate::MAX_BODY_BYTES
    /// [`MAX_REDIRECTS`]: crate::MAX_REDIRECTS
    pub async fn fetch(&self, url: &str, options: &FetchOptions) -> Result<Page> {
        let mut url = parse_target(url)?;
        // A `<meta http-equiv="refresh">` redirect counts like a status-code one.
        for _ in 0..=MAX_REDIRECTS {
            match self.fetch_once(url, options).await? {
                Fetched::Page(page) => return Ok(page),
                Fetched::Refresh(target) => url = target,
            }
        }
        Err(Error::TooManyRedirects)
    }

    async fn fetch_once(&self, mut url: Url, options: &FetchOptions) -> Result<Fetched> {
        url.set_fragment(None);
        guard::check_url(&url, &self.config().allowed_ips)?;
        let timeout = self.config().fetch_timeout;
        let response = self
            .inner
            .fetch_client
            .get(url)
            .header(ACCEPT, ACCEPT_PAGES)
            .send()
            .await
            .map_err(|e| request_error(e, timeout))?;
        let mut final_url = response.url().clone();
        final_url.set_fragment(None);
        let status = response.status();
        if status.is_redirection() {
            // A redirect left unfollowed: its target could not even be requested.
            let target = response.headers().get(LOCATION).and_then(|v| v.to_str().ok());
            if let Some(target) = target.and_then(|t| final_url.join(t).ok()) {
                guard::check_url(&target, &self.config().allowed_ips)?;
            }
        }
        if !status.is_success() {
            let url = final_url.to_string();
            if matches!(status.as_u16(), 403 | 429 | 503)
                && let Ok((body, _)) = read_capped(response, 256 * 1024).await
                && is_bot_check(&String::from_utf8_lossy(&body))
            {
                return Err(Error::BotCheck { url });
            }
            return Err(Error::Status { url, status: status.as_u16() });
        }
        let media = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(MediaType::parse);
        let declared = media.as_ref().map(MediaType::kind).unwrap_or(Kind::Unknown);
        if declared == Kind::Unsupported {
            let content_type = media.map(|m| m.essence).unwrap_or_default();
            return Err(Error::Unsupported { content_type });
        }
        let (body, body_cut) =
            read_capped(response, self.config().max_body).await.map_err(|e| request_error(e, timeout))?;
        let kind = match declared {
            Kind::Unknown => sniff(&body),
            kind => kind,
        };
        let content_type = match (&media, kind) {
            (Some(media), _) if declared != Kind::Unknown => media.essence.clone(),
            (_, Kind::Html) => "text/html".to_owned(),
            (_, Kind::Text) => "text/plain".to_owned(),
            (media, _) => {
                let content_type = media.as_ref().map(|m| m.essence.clone());
                return Err(Error::Unsupported {
                    content_type: content_type.unwrap_or_else(|| "application/octet-stream".into()),
                });
            }
        };
        let charset = media.as_ref().and_then(|m| m.charset.as_deref());
        let text = decode(&body, charset, kind == Kind::Html);
        let (title, mut text) = match kind {
            Kind::Html => {
                let page = extract::html_to_text(&text, &final_url, options.links);
                if let Some(target) = page.refresh.filter(|target| *target != final_url) {
                    return Ok(Fetched::Refresh(target));
                }
                // A browser check answered with "200 OK": nothing to read.
                if page.text.chars().count() < 500 && is_bot_check(&text) {
                    return Err(Error::BotCheck { url: final_url.to_string() });
                }
                (page.title, page.text)
            }
            _ => (None, plain_text(&text)),
        };
        let max_chars = if options.max_chars == 0 { DEFAULT_MAX_CHARS } else { options.max_chars };
        let text_cut = truncate(&mut text, max_chars);
        Ok(Fetched::Page(Page {
            url: final_url.to_string(),
            title,
            text,
            truncated: body_cut || text_cut,
            content_type,
        }))
    }
}

enum Fetched {
    Page(Page),
    /// The page sends the reader elsewhere with a `<meta http-equiv="refresh">`.
    Refresh(Url),
}

/// The URL to read: `example.com/page` becomes `https://example.com/page`.
fn parse_target(raw: &str) -> Result<Url> {
    let raw = raw.trim();
    match Url::parse(raw) {
        Ok(url) => Ok(url),
        Err(url::ParseError::RelativeUrlWithoutBase) if !raw.is_empty() && !raw.starts_with('/') => {
            Url::parse(&format!("https://{raw}")).map_err(|_| Error::InvalidUrl { url: raw.to_owned() })
        }
        Err(_) => Err(Error::InvalidUrl { url: raw.to_owned() }),
    }
}

/// Turns reqwest's error into the guard's refusal when there is one, or a timeout.
fn request_error(error: reqwest::Error, timeout: Duration) -> Error {
    if let Some(refusal) = guard::refusal_in(&error) {
        return refusal.into();
    }
    if error.is_timeout() {
        return Error::Timeout { seconds: timeout.as_secs().max(1) };
    }
    Error::Http(error)
}

/// Reads at most `max` bytes of the body; `true` when there was more.
pub(crate) async fn read_capped(
    mut response: reqwest::Response,
    max: usize,
) -> Result<(Vec<u8>, bool), reqwest::Error> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        let room = max - body.len();
        if chunk.len() > room {
            body.extend_from_slice(&chunk[..room]);
            return Ok((body, true));
        }
        body.extend_from_slice(&chunk);
    }
    Ok((body, false))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Html,
    Text,
    /// No type, or a generic one: look at the bytes.
    Unknown,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MediaType {
    /// "text/html", lowercase, without parameters.
    essence: String,
    charset: Option<String>,
}

impl MediaType {
    fn parse(header: &str) -> Self {
        let mut parts = header.split(';');
        let essence = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
        let charset = parts.find_map(|p| {
            let (name, value) = p.split_once('=')?;
            name.trim().eq_ignore_ascii_case("charset").then(|| value.trim().trim_matches(['"', '\'']).to_owned())
        });
        Self { essence, charset }
    }

    fn kind(&self) -> Kind {
        let essence = self.essence.as_str();
        match essence {
            "text/html" | "application/xhtml+xml" => Kind::Html,
            "" | "application/octet-stream" | "binary/octet-stream" | "application/unknown" => Kind::Unknown,
            "application/json"
            | "application/xml"
            | "application/javascript"
            | "application/ecmascript"
            | "application/x-javascript"
            | "application/x-ndjson"
            | "application/yaml"
            | "application/x-yaml"
            | "application/toml"
            | "application/x-sh"
            | "application/sql" => Kind::Text,
            _ if essence.starts_with("text/") || essence.ends_with("+json") || essence.ends_with("+xml") => Kind::Text,
            _ => Kind::Unsupported,
        }
    }
}

/// Guesses the kind of an untyped body: HTML, plain text, or binary.
fn sniff(body: &[u8]) -> Kind {
    let head = &body[..body.len().min(1024)];
    let start = String::from_utf8_lossy(head).trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']).to_lowercase();
    if ["<!doctype html", "<html", "<head", "<body"].iter().any(|tag| start.starts_with(tag)) {
        return Kind::Html;
    }
    let sample = &body[..body.len().min(8192)];
    let utf8 = match std::str::from_utf8(sample) {
        Ok(_) => true,
        // Cut inside the last character: still text.
        Err(error) => error.error_len().is_none(),
    };
    let control = sample.iter().any(|&b| b == 0 || (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c)));
    if utf8 && !control { Kind::Text } else { Kind::Unsupported }
}

/// Decodes the body: byte order mark, then the `charset` of the header, then (HTML) a
/// `<meta charset>` in the first kilobyte, then UTF-8, or Windows-1252 when the
/// bytes are not UTF-8.
fn decode(body: &[u8], charset: Option<&str>, html: bool) -> String {
    let declared = charset
        .and_then(|label| Encoding::for_label(label.as_bytes()))
        .or_else(|| if html { meta_charset(body) } else { None });
    let encoding = declared.unwrap_or_else(|| match std::str::from_utf8(body) {
        Ok(_) => UTF_8,
        Err(error) if error.error_len().is_none() => UTF_8,
        Err(_) => WINDOWS_1252,
    });
    // `decode` honors a byte order mark over everything else.
    let (text, _, _) = encoding.decode(body);
    text.into_owned()
}

/// The encoding named by `<meta charset="…">` or `<meta http-equiv="Content-Type"
/// content="…; charset=…">` near the top of an HTML page.
fn meta_charset(body: &[u8]) -> Option<&'static Encoding> {
    let head = String::from_utf8_lossy(&body[..body.len().min(1024)]).to_ascii_lowercase();
    for tag in head.split("<meta").skip(1) {
        let tag = tag.split('>').next().unwrap_or_default();
        let Some((_, rest)) = tag.split_once("charset=") else { continue };
        let label: String = rest
            .trim_start_matches(['"', '\'', ' '])
            .chars()
            .take_while(|c| !matches!(c, '"' | '\'' | ';' | ' ' | '/'))
            .collect();
        if let Some(encoding) = Encoding::for_label(label.as_bytes()) {
            // A page that could be read this far as ASCII is not UTF-16 (HTML standard).
            return Some(if encoding == UTF_16BE || encoding == UTF_16LE { UTF_8 } else { encoding });
        }
    }
    None
}

/// Text files as they are, with `\n` line ends and without NUL characters.
fn plain_text(text: &str) -> String {
    text.replace("\r\n", "\n").replace(['\r'], "\n").replace('\0', "").trim_end().to_owned()
}

/// Keeps the first `max` characters of `text`, ending on a space or a line break
/// when there is one near the cut; `true` when something was cut.
pub(crate) fn truncate(text: &mut String, max: usize) -> bool {
    let Some((cut, _)) = text.char_indices().nth(max) else { return false };
    let back = (max / 10).min(200);
    let window = text.char_indices().nth(max - back).map_or(0, |(i, _)| i);
    let end = text[window..cut].rfind(char::is_whitespace).map_or(cut, |i| window + i);
    text.truncate(end);
    let kept = text.trim_end().len();
    text.truncate(kept);
    true
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::*;
    use crate::testutil::{LIVE_USER_AGENT, Server, test_web};

    #[test]
    fn media_types() {
        let media = MediaType::parse("Text/HTML; Charset=\"ISO-8859-1\"");
        assert_eq!(media, MediaType { essence: "text/html".into(), charset: Some("ISO-8859-1".into()) });
        let kinds = [
            ("text/html", Kind::Html),
            ("application/xhtml+xml", Kind::Html),
            ("text/plain", Kind::Text),
            ("text/markdown", Kind::Text),
            ("text/csv", Kind::Text),
            ("application/json", Kind::Text),
            ("application/ld+json", Kind::Text),
            ("application/rss+xml", Kind::Text),
            ("application/octet-stream", Kind::Unknown),
            ("", Kind::Unknown),
            ("application/pdf", Kind::Unsupported),
            ("image/png", Kind::Unsupported),
            ("application/zip", Kind::Unsupported),
            ("video/mp4", Kind::Unsupported),
        ];
        for (header, kind) in kinds {
            assert_eq!(MediaType::parse(header).kind(), kind, "{header}");
        }
    }

    #[test]
    fn sniffing_untyped_bodies() {
        assert_eq!(sniff(b"\n  <!DOCTYPE html><html></html>"), Kind::Html);
        assert_eq!(sniff("\u{feff}<HTML><body>x".as_bytes()), Kind::Html);
        assert_eq!(sniff("# Title\n\nSome text, accentuée.".as_bytes()), Kind::Text);
        assert_eq!(sniff(b"%PDF-1.7\n\x00\x01\x02binary"), Kind::Unsupported);
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n\x00\x00"), Kind::Unsupported);
        // A UTF-8 character cut by the size limit is still text.
        assert_eq!(sniff(&"é".repeat(10).as_bytes()[..19]), Kind::Text);
    }

    #[test]
    fn charsets() {
        let latin1 = b"caf\xe9 cr\xe8me";
        assert_eq!(decode(latin1, Some("iso-8859-1"), false), "café crème");
        // Not UTF-8 and no label: Windows-1252.
        assert_eq!(decode(latin1, None, false), "café crème");
        assert_eq!(decode("café".as_bytes(), None, false), "café");
        let page = b"<html><head><meta charset=\"windows-1252\"><title>R\xe9sum\xe9</title>";
        assert!(decode(page, None, true).contains("Résumé"));
        let page = b"<html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=ISO-8859-15\">\xa4";
        assert!(decode(page, None, true).ends_with('€'));
        // The header wins over the meta, the byte order mark over both.
        assert_eq!(decode("<meta charset=latin1>é".as_bytes(), Some("utf-8"), true), "<meta charset=latin1>é");
        assert_eq!(decode(b"\xef\xbb\xbfcaf\xc3\xa9", Some("iso-8859-1"), false), "café");
        // A meta claiming UTF-16 is read as UTF-8.
        assert_eq!(decode("<meta charset=utf-16>é".as_bytes(), None, true), "<meta charset=utf-16>é");
    }

    #[test]
    fn truncation_keeps_whole_characters() {
        let mut text = "abcdef".to_owned();
        assert!(!truncate(&mut text, 6));
        assert_eq!(text, "abcdef");
        assert!(truncate(&mut text, 4));
        assert_eq!(text, "abcd");

        let mut text = "é".repeat(30);
        assert!(truncate(&mut text, 7));
        assert_eq!(text, "é".repeat(7));
        let mut text = "日本語のテキスト🦀🦀🦀".to_owned();
        assert!(truncate(&mut text, 9));
        assert_eq!(text, "日本語のテキスト🦀");

        // Ends on a word boundary when one is close.
        let mut text = "one two three four five six seven eight nine ten eleven twelve thirteen".to_owned();
        assert!(truncate(&mut text, 30));
        assert_eq!(text, "one two three four five six");
        assert!(text.chars().count() <= 30);
    }

    #[test]
    fn targets() {
        assert_eq!(parse_target(" https://example.com/a ").unwrap().as_str(), "https://example.com/a");
        assert_eq!(parse_target("example.com/page?q=1").unwrap().as_str(), "https://example.com/page?q=1");
        assert!(matches!(parse_target(""), Err(Error::InvalidUrl { .. })));
        assert!(matches!(parse_target("/etc/passwd"), Err(Error::InvalidUrl { .. })));
        assert!(matches!(parse_target("http://exa mple.com"), Err(Error::InvalidUrl { .. })));
    }

    const ARTICLE: &str = r#"<!DOCTYPE html><html lang="en"><head><title>A test page</title></head><body>
        <nav><a href="/">Home</a> <a href="/about">About</a></nav>
        <main><h1>Hello</h1><p>This is the <a href="/docs">documentation</a> you asked for.</p></main>
        <footer>© Somebody</footer></body></html>"#;

    #[tokio::test]
    async fn pages_are_read_through_redirects() {
        let server = Server::start();
        server.page("/article", "text/html; charset=utf-8", ARTICLE);
        server.redirect("/old", "/article#top");
        let web = test_web(|_| {});
        let page = web.fetch(&server.url("/old#frag"), &FetchOptions::default()).await.unwrap();
        assert_eq!(page.url, server.url("/article"));
        assert_eq!(page.title.as_deref(), Some("A test page"));
        assert_eq!(page.content_type, "text/html");
        assert_eq!(
            page.text,
            format!("# Hello\n\nThis is the [documentation]({}) you asked for.", server.url("/docs"))
        );
        assert!(!page.truncated);
        let seen = server.seen();
        assert_eq!(seen[0].target, "/old");
        assert_eq!(seen[0].user_agent.as_deref(), Some("LampixIA-tests"));
        assert!(seen[0].accept.as_deref().unwrap().starts_with("text/html"));
        assert_eq!(seen[1].referer, None);
    }

    #[tokio::test]
    async fn meta_refresh_redirects_are_followed() {
        let server = Server::start();
        server.page("/article", "text/html; charset=utf-8", ARTICLE);
        let refresh = |target: &str| {
            format!(r#"<!DOCTYPE html><title>Redirect</title><meta http-equiv="Refresh" content="0; URL='{target}'"><p>Click here</p>"#)
        };
        server.page("/latest/", "text/html", &refresh("/article"));
        server.page("/hop", "text/html", &refresh("/latest/"));
        server.page("/later", "text/html", r#"<title>Scores</title><meta http-equiv="refresh" content="300; url=/article"><p>Live scores</p>"#);
        server.page("/self", "text/html", &refresh("/self"));
        server.page("/ping", "text/html", &refresh("/pong"));
        server.page("/pong", "text/html", &refresh("/ping"));
        server.page("/to-metadata", "text/html", &refresh("http://169.254.169.254/latest/meta-data/"));
        let web = test_web(|_| {});
        let read = |path: &str| {
            let (web, url) = (&web, server.url(path));
            async move { web.fetch(&url, &FetchOptions::default()).await }
        };

        let page = read("/hop").await.unwrap();
        assert_eq!((page.url.as_str(), page.title.as_deref()), (server.url("/article").as_str(), Some("A test page")));
        // A page that reloads itself later is read as it is, and so is one that refreshes in place.
        assert_eq!(read("/later").await.unwrap().title.as_deref(), Some("Scores"));
        assert_eq!(read("/self").await.unwrap().title.as_deref(), Some("Redirect"));
        assert!(matches!(read("/ping").await.unwrap_err(), Error::TooManyRedirects));
        assert!(matches!(read("/to-metadata").await.unwrap_err(), Error::Blocked { .. }));
    }

    #[tokio::test]
    async fn text_types_come_back_as_they_are() {
        let server = Server::start();
        server.page("/notes.md", "text/markdown", "# Notes\r\n\r\n- one\r\n- two\r\n");
        server.page("/data.json", "application/json", r#"{"a": [1, 2]}"#);
        server.fixed("/untyped", "200 OK", &[], "plain words, no type");
        server.fixed("/untyped.html", "200 OK", &[], "<!doctype html><title>Sniffed</title><p>Body</p>");
        server.bytes("/latin1", "text/plain; charset=iso-8859-1", b"d\xe9j\xe0 vu".to_vec());
        let web = test_web(|_| {});
        let fetch = |path: &'static str| {
            let web = web.clone();
            let url = server.url(path);
            async move { web.fetch(&url, &FetchOptions::default()).await.unwrap() }
        };
        let page = fetch("/notes.md").await;
        assert_eq!((page.text.as_str(), page.content_type.as_str()), ("# Notes\n\n- one\n- two", "text/markdown"));
        assert_eq!(page.title, None);
        assert_eq!(fetch("/data.json").await.text, r#"{"a": [1, 2]}"#);
        let page = fetch("/untyped").await;
        assert_eq!((page.text.as_str(), page.content_type.as_str()), ("plain words, no type", "text/plain"));
        let page = fetch("/untyped.html").await;
        assert_eq!(
            (page.title.as_deref(), page.text.as_str(), page.content_type.as_str()),
            (Some("Sniffed"), "Body", "text/html")
        );
        assert_eq!(fetch("/latin1").await.text, "déjà vu");
    }

    #[tokio::test]
    async fn binary_files_are_refused() {
        let server = Server::start();
        server.bytes("/doc.pdf", "application/pdf", b"%PDF-1.7 ...".to_vec());
        server.bytes("/blob", "application/octet-stream", vec![0, 1, 2, 3, 255, 0]);
        let web = test_web(|_| {});
        let error = web.fetch(&server.url("/doc.pdf"), &FetchOptions::default()).await.unwrap_err();
        assert!(
            matches!(&error, Error::Unsupported { content_type } if content_type == "application/pdf"),
            "{error:?}"
        );
        assert!(error.to_string().starts_with("PDF documents cannot be read yet"), "{error}");
        let error = web.fetch(&server.url("/blob"), &FetchOptions::default()).await.unwrap_err();
        assert!(matches!(&error, Error::Unsupported { content_type } if content_type == "application/octet-stream"));
    }

    #[tokio::test]
    async fn limits_cut_the_page() {
        let server = Server::start();
        // Bigger than the download limit: the rest is never read.
        let big = "word ".repeat(1_300_000);
        server.page("/big.txt", "text/plain", &big);
        server.page("/long.txt", "text/plain", &"é".repeat(5000));
        let web = test_web(|_| {});
        let page =
            web.fetch(&server.url("/big.txt"), &FetchOptions { max_chars: usize::MAX, links: true }).await.unwrap();
        assert!(page.truncated);
        assert!(page.text.len() <= crate::MAX_BODY_BYTES && page.text.len() > 5_000_000, "{}", page.text.len());
        let page = web.fetch(&server.url("/long.txt"), &FetchOptions { max_chars: 1000, links: true }).await.unwrap();
        assert!(page.truncated);
        assert_eq!(page.text.chars().count(), 1000);
        let page = web.fetch(&server.url("/long.txt"), &FetchOptions { max_chars: 0, links: true }).await.unwrap();
        assert!(!page.truncated && page.text.chars().count() == 5000);
    }

    #[tokio::test]
    async fn errors_and_timeouts() {
        let server = Server::start();
        server.fixed("/gone", "404 Not Found", &[("Content-Type", "text/html")], "<h1>Not here</h1>");
        server.hang("/slow");
        let challenge = r#"<html><head><title>Just a moment...</title></head><body><noscript>Enable JavaScript and cookies to continue</noscript>
            <script>window._cf_chl_opt = {};</script></body></html>"#;
        server.fixed("/cloudflare", "403 Forbidden", &[("Content-Type", "text/html")], challenge);
        let captcha = r#"<html><body><form id="challenge-form"><p>Please solve the CAPTCHA.</p></form></body></html>"#;
        server.page("/captcha-200", "text/html", captcha);
        let about =
            format!("<html><body><p>A CAPTCHA is a test. {}</p></body></html>", "More text about it. ".repeat(40));
        server.page("/about-captchas", "text/html", &about);
        for n in 0..7 {
            server.redirect(&format!("/loop{n}"), &format!("/loop{}", n + 1));
        }
        server.page("/loop7", "text/plain", "end");
        let web = test_web(|config| config.fetch_timeout = Duration::from_millis(400));
        let error = web.fetch(&server.url("/gone"), &FetchOptions::default()).await.unwrap_err();
        assert!(matches!(&error, Error::Status { status: 404, url } if url.ends_with("/gone")), "{error:?}");
        let error = web.fetch(&server.url("/cloudflare"), &FetchOptions::default()).await.unwrap_err();
        assert!(matches!(&error, Error::BotCheck { url } if url.ends_with("/cloudflare")), "{error:?}");
        let error = web.fetch(&server.url("/captcha-200"), &FetchOptions::default()).await.unwrap_err();
        assert!(matches!(&error, Error::BotCheck { .. }), "{error:?}");
        assert!(error.to_string().contains("does not get around"), "{error}");
        // A long page that only mentions CAPTCHAs is read.
        let page = web.fetch(&server.url("/about-captchas"), &FetchOptions::default()).await.unwrap();
        assert!(page.text.starts_with("A CAPTCHA is"), "{}", page.text);
        let error = web.fetch(&server.url("/slow"), &FetchOptions::default()).await.unwrap_err();
        assert!(matches!(error, Error::Timeout { seconds: 1 }), "{error:?}");
        // Five redirects are followed, not six.
        assert_eq!(web.fetch(&server.url("/loop2"), &FetchOptions::default()).await.unwrap().text, "end");
        let error = web.fetch(&server.url("/loop1"), &FetchOptions::default()).await.unwrap_err();
        assert!(matches!(error, Error::TooManyRedirects), "{error:?}");
        let error = web.fetch("ftp://example.com/file", &FetchOptions::default()).await.unwrap_err();
        assert!(matches!(&error, Error::Scheme { scheme } if scheme == "ftp"), "{error:?}");
    }

    #[tokio::test]
    async fn private_destinations_are_refused() {
        let server = Server::start();
        server.page("/secret", "text/plain", "internal data");
        let port = server.port();
        server.redirect("/to-localhost", &format!("http://localhost:{port}/secret"));
        server.redirect("/to-other-loopback", &format!("http://127.0.0.2:{port}/secret"));
        server.redirect("/to-ipv6-loopback", &format!("http://[::1]:{port}/secret"));
        server.redirect("/to-metadata", "http://169.254.169.254/latest/meta-data/");
        // 2130706434 is 127.0.0.2.
        server.redirect("/to-decimal", &format!("http://2130706434:{port}/secret"));
        server.redirect("/to-file", "file:///etc/passwd");

        // The test server itself (127.0.0.1) is allowed here, nothing else.
        let web = test_web(|_| {});
        for path in ["/to-localhost", "/to-other-loopback", "/to-ipv6-loopback", "/to-metadata", "/to-decimal"] {
            let error = web.fetch(&server.url(path), &FetchOptions::default()).await.unwrap_err();
            assert!(matches!(error, Error::Blocked { .. }), "{path}: {error:?}");
        }
        let error = web.fetch(&server.url("/to-file"), &FetchOptions::default()).await.unwrap_err();
        assert!(matches!(&error, Error::Scheme { scheme } if scheme == "file"), "{error:?}");
        assert!(server.seen().iter().all(|s| s.target != "/secret"), "{:?}", server.seen());

        // With the guard as shipped, the local server is out of reach, by address or by name.
        let web = Web::new("LampixIA-tests").unwrap();
        for url in [server.url("/secret"), format!("http://localhost:{port}/secret"), format!("http://[::1]:{port}/")] {
            let error = web.fetch(&url, &FetchOptions::default()).await.unwrap_err();
            assert!(matches!(error, Error::Blocked { .. }), "{url}: {error:?}");
        }
        assert!(server.seen().iter().all(|s| s.target != "/secret"));
        let allowed: &[IpAddr] = &web.config().allowed_ips;
        assert!(allowed.is_empty());
    }

    /// Reads real pages. `cargo test -p lampix-web -- --ignored --nocapture live_fetch`
    #[tokio::test]
    #[ignore = "reads real web pages"]
    async fn live_fetch() {
        let web = Web::new(LIVE_USER_AGENT).unwrap();
        for url in [
            "https://www.rust-lang.org/",
            "https://en.wikipedia.org/wiki/Rust_(programming_language)",
            "https://fr.wikipedia.org/wiki/Cr%C3%AApe",
            "https://doc.rust-lang.org/std/vec/struct.Vec.html",
            "https://docs.rs/tokio/latest/tokio/macro.select.html",
            "https://blog.rust-lang.org/",
            "https://raw.githubusercontent.com/rust-lang/rust/master/README.md",
            "https://api.github.com/repos/rust-lang/rust",
            "https://www.w3.org/WAI/ER/tests/xhtml/testfiles/resources/pdf/dummy.pdf",
            "https://stackoverflow.com/questions/24469955/how-do-i-use-tokioselect",
            "https://nonexistent.invalid/",
            "http://localhost/",
        ] {
            let start = std::time::Instant::now();
            match web.fetch(url, &FetchOptions { max_chars: 200_000, links: true }).await {
                Ok(page) => {
                    println!(
                        "== {url} in {:?}: {} chars, truncated {}, {} — {:?}",
                        start.elapsed(),
                        page.text.chars().count(),
                        page.truncated,
                        page.content_type,
                        page.title,
                    );
                    let preview: String = page.text.chars().take(600).collect();
                    println!("{preview}\n…");
                }
                Err(error) => println!("== {url} failed in {:?}: {error}", start.elapsed()),
            }
        }
    }
}
