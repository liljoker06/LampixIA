//! [`Web::search`]: the built-in metasearch (engines asked side by side, politely)
//! or the user's SearXNG, behind a short cache.

use std::{
    collections::HashMap,
    fmt,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use futures_util::future::join_all;
use lampix_i18n::tr;
use reqwest::{
    StatusCode,
    header::{ACCEPT, ACCEPT_LANGUAGE, RETRY_AFTER},
};

use crate::{
    DEFAULT_MAX_RESULTS, EngineReport, Error, MAX_RESULTS, Result, SearchOptions, SearchResult, SearchResults,
    SearchSource, Web,
    engines::{Engine, EngineKind, PageProblem},
    error_chain,
    fetch::read_capped,
    merge::{Hit, merge},
};

/// An engine that showed a CAPTCHA, or refused LampixIA, is left alone this long.
const CHALLENGE_PAUSE: Duration = Duration::from_secs(30 * 60);
/// After "too many requests", when the engine does not say how long to wait.
const RATE_LIMIT_PAUSE: Duration = Duration::from_secs(5 * 60);
const MAX_PAUSE: Duration = Duration::from_secs(60 * 60);
const MAX_ENGINE_BODY: usize = 2 * 1024 * 1024;
const MAX_CACHED: usize = 256;

/// A language hint read from a code such as "fr" or "pt-BR".
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Language {
    /// "fr", "pt"…
    pub primary: String,
    /// "br"… when given.
    pub region: Option<String>,
}

impl Language {
    pub fn parse(code: &str) -> Option<Self> {
        let mut parts = code.trim().split(['-', '_']);
        let primary = parts.next()?.to_ascii_lowercase();
        let letters = |s: &str, n: std::ops::RangeInclusive<usize>| {
            n.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase())
        };
        if !letters(&primary, 2..=3) || matches!(primary.as_str(), "all" | "any") {
            return None;
        }
        let region = parts.next().map(str::to_ascii_lowercase).filter(|r| letters(r, 2..=2));
        Some(Self { primary, region })
    }

    /// "fr" or "pt-BR".
    pub fn tag(&self) -> String {
        match &self.region {
            Some(region) => format!("{}-{}", self.primary, region.to_ascii_uppercase()),
            None => self.primary.clone(),
        }
    }
}

/// What the engines' requests share between clones of [`Web`].
#[derive(Default)]
pub(crate) struct State {
    cache: Mutex<HashMap<CacheKey, Cached>>,
    /// When each engine may be asked next.
    next_slot: Mutex<HashMap<EngineKind, Instant>>,
    paused: Mutex<HashMap<EngineKind, Pause>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    source: String,
    query: String,
    language: Option<String>,
}

struct Cached {
    at: Instant,
    results: Vec<SearchResult>,
    engines: Vec<EngineReport>,
}

#[derive(Debug, Clone, Copy)]
struct Pause {
    until: Instant,
    cause: PauseCause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PauseCause {
    Challenge,
    RateLimited,
    Refused(u16),
}

/// Why an engine gave no results. Written into [`EngineReport::error`].
#[derive(Debug, Clone, PartialEq, Eq)]
enum EngineFailure {
    Network(String),
    Timeout(u64),
    Status(u16),
    Refused { status: u16, minutes: u64 },
    RateLimited { minutes: u64 },
    Challenge { minutes: u64 },
    Unrecognized(String),
    Paused { cause: PauseCause, minutes: u64 },
}

impl fmt::Display for EngineFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Network(chain) => tr!("unreachable: {chain}", "injoignable : {chain}", "inaccesible: {chain}"),
            Self::Timeout(seconds) => {
                tr!("no answer within {seconds} s", "pas de réponse en {seconds} s", "sin respuesta en {seconds} s",)
            }
            Self::Status(status) => tr!("answered {status}", "a répondu {status}", "respondió {status}"),
            Self::Refused { status, minutes } => tr!(
                "refuses LampixIA ({status}); paused for {minutes} min",
                "refuse LampixIA ({status}) ; en pause pour {minutes} min",
                "rechaza LampixIA ({status}); en pausa durante {minutes} min",
            ),
            Self::RateLimited { minutes } => tr!(
                "too many requests (429); paused for {minutes} min",
                "trop de requêtes (429) ; en pause pour {minutes} min",
                "demasiadas solicitudes (429); en pausa durante {minutes} min",
            ),
            Self::Challenge { minutes } => tr!(
                "asks to prove a human is searching (CAPTCHA), which LampixIA does not do; paused for {minutes} min",
                "demande de prouver qu'un humain cherche (CAPTCHA), ce que LampixIA ne fait pas ; en pause pour {minutes} min",
                "pide demostrar que busca una persona (CAPTCHA), algo que LampixIA no hace; en pausa durante {minutes} min",
            ),
            Self::Unrecognized(detail) => tr!(
                "unrecognized answer, its layout may have changed ({detail})",
                "réponse non reconnue, sa présentation a peut-être changé ({detail})",
                "respuesta no reconocida, quizá cambió su formato ({detail})",
            ),
            Self::Paused { cause, minutes } => {
                let cause = match cause {
                    PauseCause::Challenge => tr!("a CAPTCHA", "un CAPTCHA", "un CAPTCHA"),
                    PauseCause::RateLimited => {
                        tr!("a “too many requests”", "un « trop de requêtes »", "un «demasiadas solicitudes»")
                    }
                    PauseCause::Refused(status) => {
                        tr!("a refusal ({status})", "un refus ({status})", "un rechazo ({status})")
                    }
                };
                tr!(
                    "paused for {minutes} more min after {cause}",
                    "en pause encore {minutes} min après {cause}",
                    "en pausa {minutes} min más tras {cause}",
                )
            }
        };
        f.write_str(&text)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whole minutes, rounded up, at least 1.
fn minutes(duration: Duration) -> u64 {
    duration.as_secs().div_ceil(60).max(1)
}

impl Web {
    /// Searches the web. The built-in metasearch asks its engines at the same time,
    /// each at most once per second, and merges their answers; engines that fail are
    /// listed in [`SearchResults::engines`] with the reason. The same search (query
    /// and language) within 15 minutes is answered from the cache.
    ///
    /// Fails when the query is empty, when no built-in engine answered, or when the
    /// user's SearXNG fails.
    pub async fn search(&self, query: &str, options: &SearchOptions) -> Result<SearchResults> {
        let query = crate::squash(query);
        if query.is_empty() {
            return Err(Error::EmptyQuery);
        }
        let max = match options.max_results {
            0 => DEFAULT_MAX_RESULTS,
            n => n.min(MAX_RESULTS),
        };
        let language = options.language.as_deref().and_then(Language::parse);
        let source = match &options.source {
            SearchSource::BuiltIn => "built-in".to_owned(),
            SearchSource::Searxng(base) => base.to_string(),
        };
        let key = CacheKey { source, query: query.to_lowercase(), language: language.as_ref().map(Language::tag) };
        if let Some(found) = self.cached(&key, max) {
            return Ok(found);
        }
        let (results, engines) = match &options.source {
            SearchSource::BuiltIn => self.built_in(&query, language.as_ref()).await?,
            SearchSource::Searxng(base) => self.searxng(base, &query, language.as_ref()).await?,
        };
        self.store(key, &results, &engines);
        Ok(SearchResults { results: results.into_iter().take(max).collect(), engines, cached: false })
    }

    fn cached(&self, key: &CacheKey, max: usize) -> Option<SearchResults> {
        let mut cache = lock(&self.inner.state.cache);
        let entry = cache.get(key)?;
        if entry.at.elapsed() >= self.config().cache_ttl {
            cache.remove(key);
            return None;
        }
        let results = entry.results.iter().take(max).cloned().collect();
        Some(SearchResults { results, engines: entry.engines.clone(), cached: true })
    }

    fn store(&self, key: CacheKey, results: &[SearchResult], engines: &[EngineReport]) {
        let ttl = self.config().cache_ttl;
        let mut cache = lock(&self.inner.state.cache);
        if cache.len() >= MAX_CACHED {
            cache.retain(|_, entry| entry.at.elapsed() < ttl);
        }
        if cache.len() >= MAX_CACHED
            && let Some(oldest) = cache.iter().min_by_key(|(_, entry)| entry.at).map(|(key, _)| key.clone())
        {
            cache.remove(&oldest);
        }
        cache.insert(key, Cached { at: Instant::now(), results: results.to_vec(), engines: engines.to_vec() });
    }

    async fn built_in(
        &self,
        query: &str,
        language: Option<&Language>,
    ) -> Result<(Vec<SearchResult>, Vec<EngineReport>)> {
        let engines = &self.config().engines;
        let outcomes = join_all(engines.iter().map(|engine| self.ask(engine, query, language))).await;
        let reports: Vec<EngineReport> = engines
            .iter()
            .zip(&outcomes)
            .map(|(engine, outcome)| match outcome {
                Ok(hits) => {
                    EngineReport { engine: engine.kind.name().into(), ok: true, count: hits.len(), error: None }
                }
                Err(failure) => EngineReport {
                    engine: engine.kind.name().into(),
                    ok: false,
                    count: 0,
                    error: Some(failure.to_string()),
                },
            })
            .collect();
        if outcomes.iter().all(Result::is_err) {
            return Err(Error::NoEngine { reports });
        }
        let lists: Vec<(String, Vec<Hit>)> = engines
            .iter()
            .zip(outcomes)
            .filter_map(|(engine, outcome)| Some((engine.kind.name().to_owned(), outcome.ok()?)))
            .collect();
        Ok((merge(&lists, MAX_RESULTS), reports))
    }

    /// One engine, one request: paced, timed out, its answer checked for bot walls.
    async fn ask(&self, engine: &Engine, query: &str, language: Option<&Language>) -> Result<Vec<Hit>, EngineFailure> {
        if let Some(pause) = self.pause_of(engine.kind) {
            return Err(EngineFailure::Paused { cause: pause.cause, minutes: minutes(pause.until - Instant::now()) });
        }
        let Some(url) = engine.url(query, language) else {
            return Err(EngineFailure::Unrecognized(engine.endpoint.clone()));
        };
        self.wait_turn(engine.kind).await;
        let timeout = self.config().engine_timeout;
        let mut request = self.inner.search_client.get(url).timeout(timeout).header(ACCEPT, engine.accept());
        if let Some(language) = language {
            request = request.header(ACCEPT_LANGUAGE, language.tag());
        }
        let failure = |error: reqwest::Error| {
            if error.is_timeout() {
                EngineFailure::Timeout(timeout.as_secs().max(1))
            } else {
                EngineFailure::Network(error_chain(&error))
            }
        };
        let response = request.send().await.map_err(failure)?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            let wait = retry_after(&response).unwrap_or(RATE_LIMIT_PAUSE);
            self.pause(engine.kind, wait, PauseCause::RateLimited);
            return Err(EngineFailure::RateLimited { minutes: minutes(wait) });
        }
        if status == StatusCode::FORBIDDEN {
            self.pause(engine.kind, CHALLENGE_PAUSE, PauseCause::Refused(403));
            return Err(EngineFailure::Refused { status: 403, minutes: minutes(CHALLENGE_PAUSE) });
        }
        if !status.is_success() {
            return Err(EngineFailure::Status(status.as_u16()));
        }
        let (body, _) = read_capped(response, MAX_ENGINE_BODY).await.map_err(failure)?;
        let body = String::from_utf8_lossy(&body);
        match engine.parse(&body, query, language) {
            Ok(hits) => Ok(hits.into_iter().take(MAX_RESULTS).collect()),
            Err(PageProblem::Challenge) => {
                self.pause(engine.kind, CHALLENGE_PAUSE, PauseCause::Challenge);
                Err(EngineFailure::Challenge { minutes: minutes(CHALLENGE_PAUSE) })
            }
            Err(PageProblem::Unrecognized(detail)) => Err(EngineFailure::Unrecognized(detail)),
        }
    }

    /// Waits until this engine may be asked: at most one request per
    /// `engine_interval`, whatever the number of searches running.
    async fn wait_turn(&self, kind: EngineKind) {
        let wait = {
            let mut next = lock(&self.inner.state.next_slot);
            let now = Instant::now();
            let slot = next.get(&kind).copied().filter(|t| *t > now).unwrap_or(now);
            next.insert(kind, slot + self.config().engine_interval);
            slot - now
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }

    fn pause(&self, kind: EngineKind, duration: Duration, cause: PauseCause) {
        lock(&self.inner.state.paused).insert(kind, Pause { until: Instant::now() + duration, cause });
    }

    fn pause_of(&self, kind: EngineKind) -> Option<Pause> {
        let mut paused = lock(&self.inner.state.paused);
        match paused.get(&kind) {
            Some(pause) if pause.until > Instant::now() => Some(*pause),
            Some(_) => {
                paused.remove(&kind);
                None
            }
            None => None,
        }
    }
}

/// `Retry-After: <seconds>`, kept between one minute and one hour.
fn retry_after(response: &reqwest::Response) -> Option<Duration> {
    let seconds: u64 = response.headers().get(RETRY_AFTER)?.to_str().ok()?.trim().parse().ok()?;
    Some(Duration::from_secs(seconds).clamp(Duration::from_secs(60), MAX_PAUSE))
}

#[cfg(test)]
mod tests {
    use lampix_i18n::{Lang, with_lang};

    use super::*;
    use crate::testutil::{Server, test_web};

    #[test]
    fn language_codes() {
        let fr = Language::parse("fr").unwrap();
        assert_eq!((fr.primary.as_str(), fr.region.as_deref()), ("fr", None));
        assert_eq!(Language::parse("pt-BR").unwrap().tag(), "pt-BR");
        assert_eq!(Language::parse(" EN_us ").unwrap().tag(), "en-US");
        assert_eq!(Language::parse("es-419").unwrap().tag(), "es");
        for code in ["", "all", "auto-ish", "x", "français", "12"] {
            assert_eq!(Language::parse(code), None, "{code}");
        }
    }

    #[test]
    fn failures_are_explained_in_the_language_of_the_moment() {
        let failure = EngineFailure::Challenge { minutes: 30 };
        assert!(failure.to_string().contains("CAPTCHA"), "{failure}");
        assert!(with_lang(Lang::Fr, || failure.to_string()).contains("en pause pour 30 min"));
        let failure = EngineFailure::Paused { cause: PauseCause::RateLimited, minutes: 4 };
        assert_eq!(failure.to_string(), "paused for 4 more min after a “too many requests”");
        assert_eq!(with_lang(Lang::Es, || failure.to_string()), "en pausa 4 min más tras un «demasiadas solicitudes»");
        assert_eq!(minutes(Duration::from_secs(61)), 2);
        assert_eq!(minutes(Duration::ZERO), 1);
    }

    const DDG_ONE: &str = r#"<html><body><div class="result web-result"><h2><a class="result__a"
        href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fshared.example%2F">Shared page</a></h2>
        <a class="result__snippet">From DuckDuckGo</a></div></body></html>"#;
    const MWMBL_TWO: &str = r#"[{"url": "https://mwmbl-only.example/", "title": [{"value": "Mwmbl only"}], "extract": []},
        {"url": "https://shared.example", "title": [{"value": "Shared page"}], "extract": [{"value": "From Mwmbl, longer excerpt"}]}]"#;
    const CHALLENGE: &str = r#"<html><body><form id="challenge-form" action="/anomaly.js"></form></body></html>"#;

    fn engines(server: &Server) -> Vec<Engine> {
        vec![
            Engine { kind: EngineKind::DuckDuckGo, endpoint: server.url("/ddg") },
            Engine { kind: EngineKind::Mwmbl, endpoint: server.url("/mwmbl") },
        ]
    }

    #[tokio::test]
    async fn engines_are_merged_cached_and_paced() {
        let server = Server::start();
        server.page("/ddg", "text/html", DDG_ONE);
        server.page("/mwmbl", "application/json", MWMBL_TWO);
        let web = test_web(|config| {
            config.engines = engines(&server);
            config.engine_interval = Duration::from_millis(500);
        });
        let options = SearchOptions { max_results: 5, language: Some("fr".into()), ..SearchOptions::default() };

        let found = web.search("  Shared   page ", &options).await.unwrap();
        assert!(!found.cached);
        let urls: Vec<&str> = found.results.iter().map(|r| r.url.as_str()).collect();
        assert_eq!(urls, ["https://shared.example/", "https://mwmbl-only.example/"]);
        assert_eq!(found.results[0].engines, ["duckduckgo", "mwmbl"]);
        assert_eq!(found.results[0].snippet, "From Mwmbl, longer excerpt");
        let reports: Vec<(&str, bool, usize)> =
            found.engines.iter().map(|r| (r.engine.as_str(), r.ok, r.count)).collect();
        assert_eq!(reports, [("duckduckgo", true, 1), ("mwmbl", true, 2)]);
        let seen = server.seen();
        assert!(seen.iter().any(|s| s.target == "/ddg?q=Shared+page&kl=fr-fr"), "{seen:?}");
        assert!(seen.iter().all(|s| s.accept_language.as_deref() == Some("fr")), "{seen:?}");

        // Same search, other spacing and case: from the cache, capped at the new maximum.
        let again = web
            .search("shared PAGE", &SearchOptions { max_results: 1, language: Some("fr".into()), ..options.clone() })
            .await
            .unwrap();
        assert!(again.cached);
        assert_eq!(again.results.len(), 1);
        assert_eq!(server.seen().len(), 2);

        // Another search waits for each engine's next turn.
        let start = Instant::now();
        web.search("other", &options).await.unwrap();
        assert!(start.elapsed() >= Duration::from_millis(350), "{:?}", start.elapsed());
        assert_eq!(server.seen().len(), 4);
    }

    #[tokio::test]
    async fn a_captcha_pauses_the_engine_and_the_others_still_answer() {
        let server = Server::start();
        server.fixed("/ddg", "202 Accepted", &[("Content-Type", "text/html")], CHALLENGE);
        server.page("/mwmbl", "application/json", MWMBL_TWO);
        let web = test_web(|config| config.engines = engines(&server));

        let found = web.search("first", &SearchOptions::default()).await.unwrap();
        assert_eq!(found.results.len(), 2);
        let ddg = &found.engines[0];
        assert!(!ddg.ok && ddg.count == 0, "{ddg:?}");
        assert!(ddg.error.as_deref().unwrap().contains("CAPTCHA"), "{ddg:?}");

        // Paused: not asked again.
        let found = web.search("second", &SearchOptions::default()).await.unwrap();
        assert!(
            found.engines[0].error.as_deref().unwrap().starts_with("paused for 30 more min"),
            "{:?}",
            found.engines
        );
        let ddg_requests = server.seen().iter().filter(|s| s.target.starts_with("/ddg")).count();
        assert_eq!(ddg_requests, 1);
    }

    #[tokio::test]
    async fn when_every_engine_fails_the_search_fails() {
        let server = Server::start();
        server.fixed("/ddg", "429 Too Many Requests", &[("Retry-After", "120")], "slow down");
        server.fixed("/mwmbl", "500 Internal Server Error", &[], "boom");
        let web = test_web(|config| config.engines = engines(&server));
        let error = web.search("anything", &SearchOptions::default()).await.unwrap_err();
        let Error::NoEngine { reports } = &error else { panic!("{error:?}") };
        assert_eq!(reports[0].error.as_deref(), Some("too many requests (429); paused for 2 min"));
        assert_eq!(reports[1].error.as_deref(), Some("answered 500"));
        assert!(error.to_string().starts_with("no search engine answered (duckduckgo: too many requests"), "{error}");
        // Failures are not cached.
        server.page("/mwmbl", "application/json", MWMBL_TWO);
        let found = web.search("anything", &SearchOptions::default()).await.unwrap();
        assert!(!found.cached && found.results.len() == 2);

        assert!(matches!(web.search(" \n ", &SearchOptions::default()).await, Err(Error::EmptyQuery)));
    }

    #[tokio::test]
    async fn slow_engines_time_out() {
        let server = Server::start();
        server.hang("/ddg");
        server.page("/mwmbl", "application/json", MWMBL_TWO);
        let web = test_web(|config| {
            config.engines = engines(&server);
            config.engine_timeout = Duration::from_millis(300);
        });
        let found = web.search("q", &SearchOptions::default()).await.unwrap();
        assert_eq!(found.engines[0].error.as_deref(), Some("no answer within 1 s"));
        assert!(found.engines[1].ok);
    }

    #[tokio::test]
    async fn changed_layouts_are_reported() {
        let server = Server::start();
        server.page("/ddg", "text/html", "<html><head><title>New look</title></head><body>…</body></html>");
        server.page("/mwmbl", "application/json", "[]");
        let web = test_web(|config| config.engines = engines(&server));
        let found = web.search("q", &SearchOptions::default()).await.unwrap();
        assert!(found.results.is_empty());
        let error = found.engines[0].error.as_deref().unwrap();
        assert!(error.starts_with("unrecognized answer") && error.contains("new look"), "{error}");
        assert_eq!(found.engines[1], EngineReport { engine: "mwmbl".into(), ok: true, count: 0, error: None });
    }

    /// Asks the real engines. `cargo test -p lampix-web -- --ignored --nocapture live_search`
    #[tokio::test]
    #[ignore = "hits the real search engines"]
    async fn live_search() {
        let web = Web::new(crate::testutil::LIVE_USER_AGENT).unwrap();
        for (query, language) in
            [("rust programming language", "en"), ("recette des crêpes", "fr"), ("tokio select macro", "en")]
        {
            let options = SearchOptions { language: Some(language.into()), ..SearchOptions::default() };
            let start = Instant::now();
            match web.search(query, &options).await {
                Ok(found) => {
                    println!("== {query} ({language}) in {:?}", start.elapsed());
                    for report in &found.engines {
                        println!("   {report:?}");
                    }
                    for result in &found.results {
                        println!("   {:?} {} — {}", result.engines, result.url, result.title);
                    }
                    let size: usize = found.results.iter().map(|r| r.title.len() + r.url.len() + r.snippet.len()).sum();
                    println!("   {} results, {size} bytes of text", found.results.len());
                }
                Err(error) => println!("== {query} ({language}) failed: {error}"),
            }
        }
    }
}
