//! Merging the engines' answers: clean URLs, one entry per page, best first.

use std::collections::HashMap;

use url::Url;

use crate::{SearchResult, shorten, squash};

/// A result as one engine returned it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

impl Hit {
    pub fn new(title: &str, url: impl Into<String>, snippet: &str) -> Self {
        Self { title: squash(title), url: url.into(), snippet: squash(snippet) }
    }
}

const MAX_TITLE_CHARS: usize = 200;
const MAX_SNIPPET_CHARS: usize = 500;

/// Query parameters that only track the click.
fn is_tracking(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("utm_")
        || name.starts_with("mtm_")
        || matches!(
            name.as_str(),
            "fbclid"
                | "gclid"
                | "gclsrc"
                | "dclid"
                | "gbraid"
                | "wbraid"
                | "msclkid"
                | "yclid"
                | "twclid"
                | "ttclid"
                | "igshid"
                | "li_fat_id"
                | "mc_cid"
                | "mc_eid"
                | "_hsenc"
                | "_hsmi"
                | "_ga"
                | "_gl"
                | "mkt_tok"
                | "oly_anon_id"
                | "oly_enc_id"
                | "vero_id"
                | "srsltid"
                | "pk_campaign"
                | "pk_kwd"
        )
}

/// Parses a result URL: `http` or `https` only, without its fragment and tracking
/// parameters. The rest of the query is kept as written.
pub(crate) fn clean_url(raw: &str) -> Option<Url> {
    let mut url = Url::parse(raw.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return None;
    }
    url.set_fragment(None);
    if let Some(query) = url.query() {
        let kept: Vec<&str> = query
            .split('&')
            .filter(|pair| !pair.is_empty() && !is_tracking(pair.split('=').next().unwrap_or_default()))
            .collect();
        let kept = kept.join("&");
        url.set_query((!kept.is_empty()).then_some(kept.as_str()));
    }
    Some(url)
}

/// The identity of a page across engines: the scheme, a leading `www.` and a
/// trailing slash do not count, nor does the order of the query parameters.
pub(crate) fn dedup_key(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    let path = url.path().trim_end_matches('/');
    let mut query: Vec<&str> = url.query().unwrap_or_default().split('&').filter(|p| !p.is_empty()).collect();
    query.sort_unstable();
    format!("{host}{port}{path}?{}", query.join("&"))
}

/// A result from a hit whose URL is already cleaned, with bounded texts.
pub(crate) fn to_result(hit: &Hit, engines: Vec<String>) -> SearchResult {
    SearchResult {
        title: shorten(&hit.title, MAX_TITLE_CHARS),
        url: hit.url.clone(),
        snippet: shorten(&hit.snippet, MAX_SNIPPET_CHARS),
        engines,
    }
}

/// Merges the engines' lists, given in engine order with each list best first.
///
/// Every appearance of a page adds `1 / rank` to its score, so the engines' top
/// results come first, taken in turn (rank 1 of each engine, then rank 2…), and a
/// page several engines agree on climbs above pages only one engine found.
pub(crate) fn merge(lists: &[(String, Vec<Hit>)], max: usize) -> Vec<SearchResult> {
    struct Entry {
        result: SearchResult,
        score: f64,
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let longest = lists.iter().map(|(_, hits)| hits.len()).max().unwrap_or(0);
    for rank in 0..longest {
        for (engine, hits) in lists {
            let Some(hit) = hits.get(rank) else { continue };
            let Some(url) = clean_url(&hit.url) else { continue };
            let score = 1.0 / (rank + 1) as f64;
            let key = dedup_key(&url);
            match index.get(&key) {
                Some(&i) => {
                    let entry = &mut entries[i];
                    entry.score += score;
                    let result = &mut entry.result;
                    if !result.engines.contains(engine) {
                        result.engines.push(engine.clone());
                    }
                    if result.url.starts_with("http:") && url.scheme() == "https" {
                        result.url = url.to_string();
                    }
                    if result.title.is_empty() {
                        result.title = shorten(&hit.title, MAX_TITLE_CHARS);
                    }
                    if hit.snippet.chars().count() > result.snippet.chars().count() {
                        result.snippet = shorten(&hit.snippet, MAX_SNIPPET_CHARS);
                    }
                }
                None => {
                    index.insert(key, entries.len());
                    let hit = Hit { url: url.to_string(), ..hit.clone() };
                    entries.push(Entry { result: to_result(&hit, vec![engine.clone()]), score });
                }
            }
        }
    }
    // Stable: equal scores keep the interleaved order.
    entries.sort_by(|a, b| b.score.total_cmp(&a.score));
    entries.into_iter().take(max).map(|e| e.result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(url: &str) -> String {
        dedup_key(&clean_url(url).unwrap())
    }

    #[test]
    fn urls_are_cleaned() {
        let url = clean_url("https://Example.COM/a/b?utm_source=x&id=3&fbclid=abc&UTM_Medium=y#part").unwrap();
        assert_eq!(url.as_str(), "https://example.com/a/b?id=3");
        let url = clean_url("https://example.com/?utm_source=x").unwrap();
        assert_eq!(url.as_str(), "https://example.com/");
        // The rest of the query is kept exactly.
        let url = clean_url("https://example.com/s?q=a+b&lang=fr%2Dfr&gclid=1").unwrap();
        assert_eq!(url.as_str(), "https://example.com/s?q=a+b&lang=fr%2Dfr");
        assert!(clean_url("javascript:alert(1)").is_none());
        assert!(clean_url("mailto:someone@example.com").is_none());
        assert!(clean_url("/relative/path").is_none());
        assert!(clean_url("ftp://example.com/file").is_none());
    }

    #[test]
    fn the_same_page_has_the_same_key() {
        let same = [
            "https://www.example.com/docs/",
            "http://example.com/docs",
            "https://EXAMPLE.com/docs#intro",
            "https://example.com/docs/?utm_campaign=spring",
            "https://example.com./docs",
        ];
        for url in same {
            assert_eq!(key(url), key(same[0]), "{url}");
        }
        assert_eq!(key("https://example.com/s?a=1&b=2"), key("https://example.com/s?b=2&a=1"));
        // Different pages stay apart: path case, query values, ports, subdomains.
        assert_ne!(key("https://example.com/Docs"), key("https://example.com/docs"));
        assert_ne!(key("https://example.com/s?a=1"), key("https://example.com/s?a=2"));
        assert_ne!(key("https://example.com:8443/"), key("https://example.com/"));
        assert_ne!(key("https://docs.example.com/"), key("https://example.com/"));
    }

    fn hits(urls: &[&str]) -> Vec<Hit> {
        urls.iter().map(|u| Hit::new(&format!("title of {u}"), *u, &format!("about {u}"))).collect()
    }

    #[test]
    fn results_are_interleaved_by_rank_and_deduplicated() {
        let lists = vec![
            ("one".to_owned(), hits(&["https://a.com/", "https://b.com/", "https://c.com/"])),
            ("two".to_owned(), hits(&["https://x.com/", "https://y.com/"])),
            ("three".to_owned(), Vec::new()),
        ];
        let merged = merge(&lists, 10);
        let urls: Vec<&str> = merged.iter().map(|r| r.url.as_str()).collect();
        assert_eq!(urls, ["https://a.com/", "https://x.com/", "https://b.com/", "https://y.com/", "https://c.com/"]);
        assert_eq!(merged[1].engines, ["two"]);
        assert_eq!(merge(&lists, 3).len(), 3);

        // A page both engines found climbs, and keeps both names and the https address.
        let lists = vec![
            ("one".to_owned(), hits(&["https://a.com/", "https://b.com/", "https://shared.com/page"])),
            ("two".to_owned(), hits(&["https://x.com/", "http://www.shared.com/page/?utm_source=two"])),
        ];
        let merged = merge(&lists, 10);
        let urls: Vec<&str> = merged.iter().map(|r| r.url.as_str()).collect();
        assert_eq!(urls, ["https://a.com/", "https://x.com/", "https://shared.com/page", "https://b.com/"]);
        assert_eq!(merged[2].engines, ["two", "one"]);
    }

    #[test]
    fn unusable_urls_are_skipped_and_texts_bounded() {
        let long = "word ".repeat(400);
        let lists = vec![(
            "one".to_owned(),
            vec![
                Hit::new("bad", "javascript:void(0)", ""),
                Hit::new("  Good \n title ", "https://good.com/", &long),
                Hit::new("Same", "https://good.com", "short"),
            ],
        )];
        let merged = merge(&lists, 10);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].title, "Good title");
        assert!(merged[0].snippet.ends_with('…'));
        assert!(merged[0].snippet.chars().count() <= MAX_SNIPPET_CHARS + 1);
    }
}
