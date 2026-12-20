//! The engines of the built-in metasearch: how to ask each one, and how to read its
//! answer.
//!
//! Only engines that answer an honest client (a User-Agent naming LampixIA, no
//! browser imitation) are used:
//!
//! - **DuckDuckGo**, its plain-HTML page for browsers without JavaScript. It often
//!   answers non-browser clients with a CAPTCHA: that is detected, reported, and the
//!   engine is left alone for half an hour.
//! - **Mwmbl**, an open-source, non-profit index with a public JSON API.
//! - **Wikipedia**, through the MediaWiki search API, in the language of the search.
//!
//! Left out (checked in December 2026 with LampixIA's User-Agent): Google (its terms
//! forbid it); Bing (answers, but with results unrelated to the query for clients
//! that are not browsers); Brave (hides result addresses behind redirects meant
//! for browsers only); Mojeek and Startpage (JavaScript or proof-of-work checks);
//! Yahoo, Qwant and Ecosia (bot walls or 403).

use std::sync::LazyLock;

use scraper::{Html, Selector};
use serde::Deserialize;
use url::Url;

use crate::{merge::Hit, search::Language, squash};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum EngineKind {
    DuckDuckGo,
    Mwmbl,
    Wikipedia,
}

impl EngineKind {
    /// The name shown in reports and results.
    pub fn name(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "duckduckgo",
            Self::Mwmbl => "mwmbl",
            Self::Wikipedia => "wikipedia",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Engine {
    pub kind: EngineKind,
    /// The address asked; `{lang}` stands for the Wikipedia language.
    pub endpoint: String,
}

/// Wikipedia's full-text search finds something for any query: only its first
/// results, and only those whose title shares a word with the query, are kept.
const WIKIPEDIA_RESULTS: usize = 3;

/// The answer is not a results page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PageProblem {
    /// A CAPTCHA or another "are you human?" check.
    Challenge,
    /// Neither results nor a "no results" message: the layout may have changed.
    Unrecognized(String),
}

impl Engine {
    pub fn built_in() -> Vec<Engine> {
        vec![
            Engine { kind: EngineKind::DuckDuckGo, endpoint: "https://html.duckduckgo.com/html/".into() },
            Engine { kind: EngineKind::Mwmbl, endpoint: "https://api.mwmbl.org/search/".into() },
            Engine { kind: EngineKind::Wikipedia, endpoint: "https://{lang}.wikipedia.org/w/api.php".into() },
        ]
    }

    pub fn url(&self, query: &str, lang: Option<&Language>) -> Option<Url> {
        let mut url = Url::parse(&self.endpoint.replace("{lang}", &wikipedia_lang(lang))).ok()?;
        {
            let mut pairs = url.query_pairs_mut();
            match self.kind {
                EngineKind::DuckDuckGo => {
                    pairs.append_pair("q", query).append_pair("kl", &duckduckgo_region(lang));
                }
                EngineKind::Mwmbl => {
                    pairs.append_pair("s", query);
                }
                EngineKind::Wikipedia => {
                    pairs
                        .append_pair("action", "query")
                        .append_pair("list", "search")
                        .append_pair("srsearch", query)
                        .append_pair("srlimit", &WIKIPEDIA_RESULTS.to_string())
                        .append_pair("srprop", "snippet")
                        .append_pair("format", "json")
                        .append_pair("formatversion", "2")
                        .append_pair("utf8", "1");
                }
            }
        }
        Some(url)
    }

    pub fn accept(&self) -> &'static str {
        match self.kind {
            EngineKind::DuckDuckGo => "text/html",
            EngineKind::Mwmbl | EngineKind::Wikipedia => "application/json",
        }
    }

    pub fn parse(&self, body: &str, query: &str, lang: Option<&Language>) -> Result<Vec<Hit>, PageProblem> {
        match self.kind {
            EngineKind::DuckDuckGo => parse_duckduckgo(body),
            EngineKind::Mwmbl => parse_mwmbl(body),
            EngineKind::Wikipedia => parse_wikipedia(body, query, &wikipedia_lang(lang)),
        }
    }
}

/// DuckDuckGo's region (`kl`): "fr-fr", "us-en"… ("wt-wt" is no region).
fn duckduckgo_region(lang: Option<&Language>) -> String {
    let Some(lang) = lang else { return "wt-wt".into() };
    if let Some(region) = &lang.region {
        let region = if region == "gb" { "uk" } else { region };
        return format!("{region}-{}", lang.primary);
    }
    let region = match lang.primary.as_str() {
        "en" => "us-en",
        "fr" => "fr-fr",
        "es" => "es-es",
        "de" => "de-de",
        "it" => "it-it",
        "pt" => "pt-pt",
        "nl" => "nl-nl",
        "pl" => "pl-pl",
        "ru" => "ru-ru",
        "uk" => "ua-uk",
        "ja" => "jp-jp",
        "zh" => "cn-zh",
        "ko" => "kr-kr",
        "sv" => "se-sv",
        "da" => "dk-da",
        "fi" => "fi-fi",
        "nb" | "no" => "no-no",
        "cs" => "cz-cs",
        "el" => "gr-el",
        "hu" => "hu-hu",
        "ro" => "ro-ro",
        "tr" => "tr-tr",
        "ar" => "xa-ar",
        "he" => "il-he",
        "ca" => "ct-ca",
        "vi" => "vn-vi",
        "th" => "th-th",
        "id" => "id-id",
        _ => "wt-wt",
    };
    region.into()
}

/// The Wikipedia edition for the language: "en" when none is given.
fn wikipedia_lang(lang: Option<&Language>) -> String {
    match lang.map(|l| l.primary.as_str()) {
        None => "en".into(),
        Some("nb") => "no".into(),
        Some(code) => code.into(),
    }
}

fn selector(css: &str) -> Selector {
    Selector::parse(css).expect("valid selector")
}

static DDG_RESULT: LazyLock<Selector> = LazyLock::new(|| selector("div.result"));
static DDG_TITLE: LazyLock<Selector> = LazyLock::new(|| selector("a.result__a"));
static DDG_SNIPPET: LazyLock<Selector> = LazyLock::new(|| selector(".result__snippet"));
static DDG_NO_RESULTS: LazyLock<Selector> = LazyLock::new(|| selector(".no-results, .result--no-result"));

/// Results are `div.result` blocks (ads carry `result--ad`), each with an
/// `a.result__a` title link and a `.result__snippet` excerpt.
fn parse_duckduckgo(body: &str) -> Result<Vec<Hit>, PageProblem> {
    let page = Html::parse_document(body);
    let mut hits = Vec::new();
    for result in page.select(&DDG_RESULT) {
        let classes = result.value().attr("class").unwrap_or_default();
        if classes.contains("result--ad") || classes.contains("result--no-result") {
            continue;
        }
        let Some(link) = result.select(&DDG_TITLE).next() else { continue };
        let Some(url) = link.attr("href").and_then(duckduckgo_target) else { continue };
        let title = squash(&link.text().collect::<String>());
        if title.is_empty() {
            continue;
        }
        let snippet = result.select(&DDG_SNIPPET).next().map(|s| s.text().collect::<String>()).unwrap_or_default();
        hits.push(Hit::new(&title, url, &snippet));
    }
    if hits.is_empty() && page.select(&DDG_NO_RESULTS).next().is_none() {
        return Err(page_problem(body));
    }
    Ok(hits)
}

/// The page a DuckDuckGo result link leads to. Links go through
/// `//duckduckgo.com/l/?uddg=<the page, encoded>`; ads go through `y.js`.
pub(crate) fn duckduckgo_target(href: &str) -> Option<String> {
    let base = Url::parse("https://html.duckduckgo.com/html/").expect("valid URL");
    let url = base.join(href.trim()).ok()?;
    let host = url.host_str()?;
    let target = if host == "duckduckgo.com" || host.ends_with(".duckduckgo.com") {
        if url.path().trim_end_matches('/') != "/l" {
            return None;
        }
        let encoded = url.query_pairs().find(|(name, _)| name == "uddg")?.1;
        Url::parse(&encoded).ok()?
    } else {
        url
    };
    matches!(target.scheme(), "http" | "https").then(|| target.to_string())
}

#[derive(Deserialize)]
struct MwmblResult {
    url: String,
    #[serde(default)]
    title: Vec<MwmblSpan>,
    #[serde(default)]
    extract: Vec<MwmblSpan>,
}

/// Mwmbl splits texts into spans to mark the matched words in bold.
#[derive(Deserialize)]
struct MwmblSpan {
    #[serde(default)]
    value: String,
}

fn join_spans(spans: &[MwmblSpan]) -> String {
    spans.iter().map(|s| s.value.as_str()).collect()
}

fn parse_mwmbl(body: &str) -> Result<Vec<Hit>, PageProblem> {
    let results: Vec<MwmblResult> = serde_json::from_str(body).map_err(|e| unrecognized_json(body, &e))?;
    Ok(results.iter().map(|r| Hit::new(&join_spans(&r.title), r.url.clone(), &join_spans(&r.extract))).collect())
}

#[derive(Deserialize)]
struct WikipediaAnswer {
    query: Option<WikipediaQuery>,
    error: Option<WikipediaError>,
}

#[derive(Deserialize)]
struct WikipediaQuery {
    #[serde(default)]
    search: Vec<WikipediaPage>,
}

#[derive(Deserialize)]
struct WikipediaPage {
    title: String,
    #[serde(default)]
    snippet: String,
}

#[derive(Deserialize)]
struct WikipediaError {
    #[serde(default)]
    info: String,
}

fn parse_wikipedia(body: &str, query: &str, lang: &str) -> Result<Vec<Hit>, PageProblem> {
    let answer: WikipediaAnswer = serde_json::from_str(body).map_err(|e| unrecognized_json(body, &e))?;
    let Some(found) = answer.query else {
        let reason = answer.error.map(|e| e.info).unwrap_or_else(|| "no \"query\" in the answer".into());
        return Err(PageProblem::Unrecognized(reason));
    };
    let words = significant_words(query);
    let mut hits = Vec::new();
    for page in found.search.iter().take(WIKIPEDIA_RESULTS) {
        if !shares_a_word(&page.title, &words) {
            continue;
        }
        let Ok(mut url) = Url::parse(&format!("https://{lang}.wikipedia.org/wiki/")) else { continue };
        url.path_segments_mut().expect("http URL").pop_if_empty().push(&page.title.replace(' ', "_"));
        // The snippet is HTML: `<span class="searchmatch">` around matched words, entities.
        let snippet = Html::parse_fragment(&page.snippet).root_element().text().collect::<String>();
        hits.push(Hit::new(&page.title, url.to_string(), &snippet));
    }
    Ok(hits)
}

const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "what", "how", "les", "des", "une", "pour", "dans", "avec", "est", "que", "qui",
    "los", "las", "una", "por", "con", "para", "del", "como",
];

/// The query's words of three letters or more, lowercased, common words left out.
fn significant_words(query: &str) -> Vec<String> {
    query
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !STOP_WORDS.contains(&w.as_str()))
        .collect()
}

/// Whether the title has one of `words`, allowing a different ending: "crêpe" for
/// "crêpes", "programmer" for "programming" (a common start of 4 letters or more,
/// at most 3 letters short of the shorter word).
fn shares_a_word(title: &str, words: &[String]) -> bool {
    title.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).any(|t| {
        words.iter().any(|w| {
            let common = t.chars().zip(w.chars()).take_while(|(a, b)| a == b).count();
            let shorter = t.chars().count().min(w.chars().count());
            t == *w || (common >= 4 && common + 3 >= shorter)
        })
    })
}

fn unrecognized_json(body: &str, error: &serde_json::Error) -> PageProblem {
    match page_problem(body) {
        PageProblem::Challenge => PageProblem::Challenge,
        PageProblem::Unrecognized(_) => PageProblem::Unrecognized(error.to_string()),
    }
}

/// Words that mark a bot check rather than a page.
const CHALLENGE_MARKERS: &[&str] = &[
    "captcha",
    "anomaly-modal",
    "challenge-form",
    "bots use duckduckgo",
    "unusual traffic",
    "are you a robot",
    "not a robot",
    "verify you are human",
    "cf-challenge",
    "cf-chl-",
    "_cf_chl_opt",
    "/cdn-cgi/challenge-platform/",
    "enable javascript and cookies to continue",
];

/// The start of `body`, lowercased, where bot checks show themselves.
fn head_of(body: &str) -> String {
    let mut end = body.len().min(256 * 1024);
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    body[..end].to_lowercase()
}

/// Whether the page is a CAPTCHA or a browser check rather than content.
pub(crate) fn is_bot_check(body: &str) -> bool {
    let head = head_of(body);
    CHALLENGE_MARKERS.iter().any(|m| head.contains(m))
}

/// What a page without results is: a bot check, or something unexpected.
pub(crate) fn page_problem(body: &str) -> PageProblem {
    if is_bot_check(body) {
        return PageProblem::Challenge;
    }
    let head = head_of(body);
    let title = head
        .split_once("<title")
        .and_then(|(_, rest)| rest.split_once('>'))
        .and_then(|(_, rest)| rest.split_once("</title"))
        .map(|(title, _)| squash(title))
        .filter(|t| !t.is_empty());
    PageProblem::Unrecognized(match title {
        Some(title) => format!("page \"{title}\""),
        None => format!("{} bytes without results", body.len()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mirrors the structure of DuckDuckGo's HTML results (synthetic content).
    const DDG_PAGE: &str = r#"<!DOCTYPE html><html><head><title>rust at DuckDuckGo</title></head><body>
<div id="links" class="results">
  <div class="result results_links results_links_deep result--ad">
    <div class="links_main links_deep result__body">
      <h2 class="result__title"><a rel="nofollow" class="result__a" href="https://duckduckgo.com/y.js?ad_domain=shop.example&amp;u3=x">Buy rust remover</a></h2>
      <a class="result__snippet" href="https://duckduckgo.com/y.js?ad_domain=shop.example">Best prices.</a>
    </div>
  </div>
  <div class="result results_links results_links_deep web-result ">
    <div class="links_main links_deep result__body">
      <h2 class="result__title">
        <a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.rust-lang.example%2Flearn%3Fx%3D1%26y%3D2&amp;rut=abc123">Learn <b>Rust</b></a>
      </h2>
      <div class="result__extras"><div class="result__extras__url">
        <a class="result__url" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.rust-lang.example%2Flearn">www.rust-lang.example/learn</a>
      </div></div>
      <a class="result__snippet" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.rust-lang.example%2Flearn">A language empowering <b>everyone</b>
        to build reliable software.</a>
      <div class="clear"></div>
    </div>
  </div>
  <div class="result results_links results_links_deep web-result ">
    <div class="links_main links_deep result__body">
      <h2 class="result__title"><a rel="nofollow" class="result__a" href="https://docs.example.org/book/">The Book &amp; more</a></h2>
      <a class="result__snippet" href="https://docs.example.org/book/">Read it online.</a>
    </div>
  </div>
  <div class="result results_links web-result"><div class="result__body">
    <h2 class="result__title"><a class="result__a" href="javascript:void(0)">Broken</a></h2>
  </div></div>
  <div class="nav-link"><form action="/html/" method="post"><input type="submit" class="btn btn--alt" value="Next"></form></div>
</div></body></html>"#;

    #[test]
    fn duckduckgo_results_are_read() {
        let hits = parse_duckduckgo(DDG_PAGE).unwrap();
        assert_eq!(
            hits,
            [
                Hit::new(
                    "Learn Rust",
                    "https://www.rust-lang.example/learn?x=1&y=2",
                    "A language empowering everyone to build reliable software."
                ),
                Hit::new("The Book & more", "https://docs.example.org/book/", "Read it online."),
            ]
        );
    }

    #[test]
    fn duckduckgo_empty_pages_and_challenges() {
        let empty = r#"<html><body><div id="links" class="results">
            <div class="result result--no-result"><div class="no-results">No results.</div></div></div></body></html>"#;
        assert_eq!(parse_duckduckgo(empty), Ok(Vec::new()));

        let challenge = r#"<html><head><title>DuckDuckGo</title></head><body>
            <div class="anomaly-modal__mask"><div class="anomaly-modal__modal">
            <div class="anomaly-modal__title">Unfortunately, bots use DuckDuckGo too.</div>
            <form id="challenge-form" action="//duckduckgo.com/anomaly.js?sv=html" method="POST"></form>
            </div></div></body></html>"#;
        assert_eq!(parse_duckduckgo(challenge), Err(PageProblem::Challenge));

        let other = "<html><head><title>Maintenance</title></head><body><p>Back soon</p></body></html>";
        assert_eq!(parse_duckduckgo(other), Err(PageProblem::Unrecognized("page \"maintenance\"".into())));
    }

    #[test]
    fn duckduckgo_redirects_are_decoded() {
        let cases = [
            ("//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa%3Fb%3Dc&rut=1", Some("https://example.com/a?b=c")),
            ("/l/?uddg=https%3A%2F%2Fexample.com%2F%C3%A9t%C3%A9", Some("https://example.com/%C3%A9t%C3%A9")),
            ("https://duckduckgo.com/l/?kh=-1&uddg=http%3A%2F%2Fexample.org%2F", Some("http://example.org/")),
            ("https://example.net/direct", Some("https://example.net/direct")),
            ("https://duckduckgo.com/y.js?ad_domain=x&u3=https%3A%2F%2Fads.example", None),
            ("//duckduckgo.com/l/?uddg=javascript%3Aalert(1)", None),
            ("//duckduckgo.com/l/?rut=1", None),
            ("/html/?q=next", None),
            ("javascript:void(0)", None),
        ];
        for (href, expected) in cases {
            assert_eq!(duckduckgo_target(href).as_deref(), expected, "{href}");
        }
    }

    #[test]
    fn mwmbl_results_are_read() {
        let body = r#"[
            {"url": "https://blog.example.org/rust", "title": [{"value": "The ", "is_bold": false}, {"value": "Rust", "is_bold": true}, {"value": " Blog", "is_bold": false}],
             "extract": [{"value": "Empowering ", "is_bold": false}, {"value": "everyone", "is_bold": true}], "source": "mwmbl"},
            {"url": "http://example.com/", "title": [], "extract": [], "source": "user"}
        ]"#;
        let hits = parse_mwmbl(body).unwrap();
        assert_eq!(
            hits,
            [
                Hit::new("The Rust Blog", "https://blog.example.org/rust", "Empowering everyone"),
                Hit::new("", "http://example.com/", ""),
            ]
        );
        assert!(matches!(parse_mwmbl("<html>oops</html>"), Err(PageProblem::Unrecognized(_))));
        assert_eq!(parse_mwmbl("<html><p>Please solve this captcha</p></html>"), Err(PageProblem::Challenge));
    }

    #[test]
    fn wikipedia_results_are_read_and_filtered() {
        let body = r#"{"batchcomplete": true, "query": {"searchinfo": {"totalhits": 3}, "search": [
            {"ns": 0, "title": "Crêpe Suzette", "pageid": 1, "snippet": "Tartiner les <span class=\"searchmatch\">crêpes</span> d&#039;une préparation"},
            {"ns": 0, "title": "Socca (food)", "pageid": 2, "snippet": "A thin <span class=\"searchmatch\">pancake</span>"},
            {"ns": 0, "title": "C++ (langage)", "pageid": 3, "snippet": "Les <span class=\"searchmatch\">crêpes</span> du C++"},
            {"ns": 0, "title": "Crêpe", "pageid": 4, "snippet": "beyond the first three"}
        ]}}"#;
        let hits = parse_wikipedia(body, "recette des crêpes C++", "fr").unwrap();
        assert_eq!(
            hits,
            [Hit::new(
                "Crêpe Suzette",
                "https://fr.wikipedia.org/wiki/Cr%C3%AApe_Suzette",
                "Tartiner les crêpes d'une préparation"
            )]
        );
        let hits = parse_wikipedia(body, "C++ langage", "fr").unwrap();
        assert_eq!(hits[0].url, "https://fr.wikipedia.org/wiki/C++_(langage)");

        let error = r#"{"error": {"code": "missingparam", "info": "The \"srsearch\" parameter must be set."}}"#;
        assert_eq!(
            parse_wikipedia(error, "x", "en"),
            Err(PageProblem::Unrecognized("The \"srsearch\" parameter must be set.".into()))
        );
    }

    #[test]
    fn title_words_match_loosely() {
        let words = significant_words("How does the Rust programming language work?");
        assert_eq!(words, ["does", "rust", "programming", "language", "work"]);
        assert!(shares_a_word("Rust (programming language)", &words));
        assert!(shares_a_word("Programmer", &significant_words("programming")));
        assert!(!shares_a_word("Filip Ćustić", &significant_words("tokio select macro")));
        assert!(!shares_a_word("The", &significant_words("the")));
    }

    #[test]
    fn requests_carry_the_language() {
        let fr = Language::parse("fr");
        let engines = Engine::built_in();
        let ddg = engines[0].url("crêpes au sucre", fr.as_ref()).unwrap();
        assert_eq!(ddg.as_str(), "https://html.duckduckgo.com/html/?q=cr%C3%AApes+au+sucre&kl=fr-fr");
        let ddg = engines[0].url("x", Language::parse("en-GB").as_ref()).unwrap();
        assert!(ddg.as_str().ends_with("kl=uk-en"), "{ddg}");
        let ddg = engines[0].url("x", None).unwrap();
        assert!(ddg.as_str().ends_with("kl=wt-wt"), "{ddg}");
        let mwmbl = engines[1].url("a b", fr.as_ref()).unwrap();
        assert_eq!(mwmbl.as_str(), "https://api.mwmbl.org/search/?s=a+b");
        let wiki = engines[2].url("a b", fr.as_ref()).unwrap();
        assert!(wiki.as_str().starts_with("https://fr.wikipedia.org/w/api.php?action=query&list=search&srsearch=a+b"));
        let wiki = engines[2].url("a", None).unwrap();
        assert_eq!(wiki.host_str(), Some("en.wikipedia.org"));
    }
}
