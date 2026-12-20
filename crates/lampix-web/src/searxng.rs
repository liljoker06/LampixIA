//! The user's own SearXNG instance, through its JSON API (`/search?format=json`).
//!
//! The address is the user's choice and may be on this machine or the local
//! network, so it goes through the search client, without the fetch guard.

use std::collections::HashMap;

use reqwest::{StatusCode, header::ACCEPT};
use serde::Deserialize;
use url::Url;

use crate::{
    EngineReport, Error, MAX_BODY_BYTES, MAX_RESULTS, Result, SearchResult, Web,
    fetch::read_capped,
    merge::{Hit, clean_url, dedup_key, to_result},
    search::Language,
};

#[derive(Deserialize)]
struct Answer {
    results: Vec<Item>,
    /// `[["engine", "reason"], …]`
    #[serde(default)]
    unresponsive_engines: Vec<Vec<serde_json::Value>>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    engine: Option<String>,
    #[serde(default)]
    engines: Vec<String>,
}

/// `base/search?q=…&format=json`, whether `base` ends with a slash or not, and even
/// when the user pasted the address of the search page itself.
fn search_url(base: &Url, query: &str, language: Option<&Language>) -> Result<Url> {
    if !matches!(base.scheme(), "http" | "https") {
        return Err(Error::Scheme { scheme: base.scheme().to_owned() });
    }
    let mut url = base.clone();
    url.set_query(None);
    url.set_fragment(None);
    let path = url.path().trim_end_matches('/');
    let path = path.strip_suffix("/search").unwrap_or(path).to_owned();
    url.set_path(&format!("{path}/search"));
    url.query_pairs_mut().append_pair("q", query).append_pair("format", "json");
    if let Some(language) = language {
        url.query_pairs_mut().append_pair("language", &language.tag());
    }
    Ok(url)
}

impl Web {
    /// Checks that `base` is a SearXNG instance LampixIA can use (the "Test" button of
    /// the settings): it answers a small search in JSON. The error says what to fix,
    /// such as enabling the JSON format in `settings.yml`.
    pub async fn check_searxng(&self, base: &Url) -> Result<()> {
        self.searxng(base, "searxng", None).await.map(|_| ())
    }

    pub(crate) async fn searxng(
        &self,
        base: &Url,
        query: &str,
        language: Option<&Language>,
    ) -> Result<(Vec<SearchResult>, Vec<EngineReport>)> {
        let url = search_url(base, query, language)?;
        let base_text = base.to_string();
        let unreachable = |error| Error::SearxngUnreachable { base: base_text.clone(), error };
        let response = self
            .inner
            .search_client
            .get(url)
            .timeout(self.config().searxng_timeout)
            .header(ACCEPT, "application/json")
            .send()
            .await
            .map_err(unreachable)?;
        match response.status() {
            StatusCode::FORBIDDEN => return Err(Error::SearxngJsonDisabled { base: base_text }),
            StatusCode::TOO_MANY_REQUESTS => return Err(Error::SearxngLimited { base: base_text }),
            status if !status.is_success() => {
                return Err(Error::SearxngStatus { base: base_text, status: status.as_u16() });
            }
            _ => {}
        }
        let (body, _) = read_capped(response, MAX_BODY_BYTES).await.map_err(unreachable)?;
        let answer: Answer = serde_json::from_slice(&body).map_err(|_| Error::NotSearxng { base: base_text })?;
        Ok(read_answer(answer))
    }
}

/// SearXNG has already ranked and merged its engines' results: they are kept in its
/// order, cleaned and deduplicated like the built-in ones; the engines are counted
/// from the results, and the unresponsive ones are listed with their reason.
fn read_answer(answer: Answer) -> (Vec<SearchResult>, Vec<EngineReport>) {
    let mut counts: Vec<(String, usize)> = Vec::new();
    let mut results: Vec<SearchResult> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for item in answer.results {
        let Some(url) = item.url.as_deref().and_then(clean_url) else { continue };
        let mut engines = item.engines;
        if engines.is_empty() {
            engines.extend(item.engine);
        }
        for engine in &engines {
            match counts.iter_mut().find(|(name, _)| name == engine) {
                Some((_, count)) => *count += 1,
                None => counts.push((engine.clone(), 1)),
            }
        }
        let key = dedup_key(&url);
        if let Some(&i) = index.get(&key) {
            let known = &mut results[i].engines;
            for engine in engines {
                if !known.contains(&engine) {
                    known.push(engine);
                }
            }
        } else if results.len() < MAX_RESULTS {
            index.insert(key, results.len());
            let hit =
                Hit::new(item.title.as_deref().unwrap_or_default(), url, item.content.as_deref().unwrap_or_default());
            results.push(to_result(&hit, engines));
        }
    }
    let mut reports: Vec<EngineReport> =
        counts.into_iter().map(|(engine, count)| EngineReport { engine, ok: true, count, error: None }).collect();
    for entry in answer.unresponsive_engines {
        let text = |i: usize| entry.get(i).and_then(|v| v.as_str()).unwrap_or_default().to_owned();
        reports.push(EngineReport { engine: text(0), ok: false, count: 0, error: Some(text(1)) });
    }
    if reports.is_empty() {
        reports.push(EngineReport { engine: "searxng".into(), ok: true, count: 0, error: None });
    }
    (results, reports)
}

#[cfg(test)]
mod tests {
    use lampix_i18n::{Lang, with_lang};

    use super::*;
    use crate::{
        SearchOptions, SearchSource,
        testutil::{Server, test_web},
    };

    #[test]
    fn search_addresses() {
        let fr = Language::parse("fr-FR");
        for base in [
            "http://localhost:8888",
            "http://localhost:8888/",
            "http://localhost:8888/search",
            "http://localhost:8888/search?q=old#x",
        ] {
            let url = search_url(&Url::parse(base).unwrap(), "a b", fr.as_ref()).unwrap();
            assert_eq!(url.as_str(), "http://localhost:8888/search?q=a+b&format=json&language=fr-FR", "{base}");
        }
        let url = search_url(&Url::parse("https://example.org/searx/").unwrap(), "x", None).unwrap();
        assert_eq!(url.as_str(), "https://example.org/searx/search?q=x&format=json");
        let url = search_url(&Url::parse("https://example.org/searx").unwrap(), "x", None).unwrap();
        assert_eq!(url.as_str(), "https://example.org/searx/search?q=x&format=json");
        assert!(matches!(search_url(&Url::parse("ftp://example.org/").unwrap(), "x", None), Err(Error::Scheme { .. })));
    }

    const ANSWER: &str = r#"{
        "query": "rust", "number_of_results": 0,
        "results": [
            {"url": "https://www.rust-lang.org/?utm_source=searx", "title": "Rust", "content": "A language", "engine": "bing", "engines": ["bing", "duckduckgo"], "score": 4.0, "category": "general"},
            {"url": "https://doc.rust-lang.org/book/", "title": "The Book", "content": null, "engine": "brave", "score": 1.0},
            {"title": "no url"}
        ],
        "answers": [], "corrections": [], "infoboxes": [], "suggestions": [],
        "unresponsive_engines": [["qwant", "CAPTCHA"], ["startpage", "timeout"]]
    }"#;

    #[tokio::test]
    async fn searxng_results_are_mapped() {
        let server = Server::start();
        server.page("/search", "application/json", ANSWER);
        let web = test_web(|_| {});
        let base = Url::parse(&server.url("/")).unwrap();
        let options = SearchOptions {
            language: Some("fr".into()),
            source: SearchSource::Searxng(base.clone()),
            ..SearchOptions::default()
        };
        let found = web.search("rust", &options).await.unwrap();
        assert_eq!(
            found.results,
            [
                SearchResult {
                    title: "Rust".into(),
                    url: "https://www.rust-lang.org/".into(),
                    snippet: "A language".into(),
                    engines: vec!["bing".into(), "duckduckgo".into()],
                },
                SearchResult {
                    title: "The Book".into(),
                    url: "https://doc.rust-lang.org/book/".into(),
                    snippet: String::new(),
                    engines: vec!["brave".into()],
                },
            ]
        );
        let reports: Vec<(&str, bool, usize, Option<&str>)> =
            found.engines.iter().map(|r| (r.engine.as_str(), r.ok, r.count, r.error.as_deref())).collect();
        assert_eq!(
            reports,
            [
                ("bing", true, 1, None),
                ("duckduckgo", true, 1, None),
                ("brave", true, 1, None),
                ("qwant", false, 0, Some("CAPTCHA")),
                ("startpage", false, 0, Some("timeout")),
            ]
        );
        assert_eq!(server.seen()[0].target, "/search?q=rust&format=json&language=fr");
        web.check_searxng(&base).await.unwrap();
    }

    #[tokio::test]
    async fn searxng_problems_say_what_to_fix() {
        let server = Server::start();
        let web = test_web(|_| {});
        let base = |path: &str| Url::parse(&server.url(path)).unwrap();

        server.fixed("/json-off/search", "403 Forbidden", &[("Content-Type", "text/html")], "<h1>Forbidden</h1>");
        let error = web.check_searxng(&base("/json-off/")).await.unwrap_err();
        assert!(matches!(error, Error::SearxngJsonDisabled { .. }), "{error:?}");
        assert!(error.to_string().contains("add `json` to `formats`"), "{error}");
        assert!(with_lang(Lang::Fr, || error.to_string()).contains("ajoutez `json` à `formats`"));

        server.fixed("/limited/search", "429 Too Many Requests", &[], "Too Many Requests");
        let error = web.check_searxng(&base("/limited")).await.unwrap_err();
        assert!(matches!(error, Error::SearxngLimited { .. }), "{error:?}");
        assert!(error.to_string().contains("limiter: false"), "{error}");

        server.page("/not-searxng/search", "text/html", "<html><body>Some blog</body></html>");
        let error = web.check_searxng(&base("/not-searxng/")).await.unwrap_err();
        assert!(matches!(error, Error::NotSearxng { .. }), "{error:?}");

        let error = web.check_searxng(&base("/missing/")).await.unwrap_err();
        assert!(matches!(error, Error::SearxngStatus { status: 404, .. }), "{error:?}");
        assert!(error.to_string().ends_with("answered 404 Not Found"), "{error}");

        // Nothing listens on port 9 of 127.0.0.1 (discard): unreachable.
        let error = web.check_searxng(&Url::parse("http://127.0.0.1:9/").unwrap()).await.unwrap_err();
        assert!(matches!(error, Error::SearxngUnreachable { .. }), "{error:?}");
        assert!(error.to_string().starts_with("SearXNG unreachable at http://127.0.0.1:9/"), "{error}");
    }

    #[tokio::test]
    async fn the_users_searxng_may_be_local_without_the_test_exception() {
        let server = Server::start();
        server.page("/search", "application/json", r#"{"results": []}"#);
        let web = Web::new("LampixIA-tests").unwrap();
        web.check_searxng(&Url::parse(&server.url("/")).unwrap()).await.unwrap();
        let host = format!("http://localhost:{}/", server.port());
        web.check_searxng(&Url::parse(&host).unwrap()).await.unwrap();
    }
}
