//! Web search and page reading for local models, the way hosted assistants do it,
//! but with no account, no API key and no monthly quota: every request leaves from
//! the user's own machine.
//!
//! - [`Web::search`] asks a small built-in metasearch engine (the public results of a
//!   few search engines, queried side by side, merged and deduplicated, as SearXNG
//!   does) or the user's own SearXNG instance.
//! - [`Web::fetch`] downloads a page with plain HTTP (no browser), keeps its main
//!   content and turns it into light Markdown for the model.
//!
//! LampixIA is an honest client: its User-Agent says who it is, it paces its requests
//! to each engine, and an engine that answers with a CAPTCHA or refuses it is reported
//! as unavailable and left alone for a while, never worked around.
//!
//! The model chooses the pages it reads, and pages can carry prompt injection, so
//! [`Web::fetch`] only reaches public internet addresses: never this computer, the
//! local network or a private range, whatever the URL, its redirects or its DNS
//! answers say.

mod engines;
mod extract;
mod fetch;
mod guard;
mod merge;
mod search;
mod searxng;
#[cfg(test)]
mod testutil;

use std::{fmt, net::IpAddr, sync::Arc, time::Duration};

use lampix_i18n::{pick, tr};
use serde::{Deserialize, Serialize};

/// Results returned when [`SearchOptions::max_results`] is 0.
pub const DEFAULT_MAX_RESULTS: usize = 10;
/// The most results one search returns.
pub const MAX_RESULTS: usize = 50;
/// Characters of text kept when [`FetchOptions::max_chars`] is 0.
pub const DEFAULT_MAX_CHARS: usize = 20_000;
/// The most bytes [`Web::fetch`] downloads from one page; the rest is left unread.
pub const MAX_BODY_BYTES: usize = 5 * 1024 * 1024;
/// The most redirects [`Web::fetch`] follows.
pub const MAX_REDIRECTS: usize = 5;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Web search and page reading. Cheap to clone: clones share their HTTP clients, the
/// search cache and the pacing of each engine.
#[derive(Clone)]
pub struct Web {
    inner: Arc<Inner>,
}

struct Inner {
    config: Config,
    /// Search engines and the user's SearXNG: fixed or user-chosen destinations.
    search_client: reqwest::Client,
    /// Pages the model asked for: public addresses only, no proxy.
    fetch_client: reqwest::Client,
    state: search::State,
}

/// Limits and destinations. Only tests change them.
#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub engines: Vec<engines::Engine>,
    /// Minimum time between two requests to the same engine.
    pub engine_interval: Duration,
    pub engine_timeout: Duration,
    pub searxng_timeout: Duration,
    /// For the whole page: connection, redirects and body.
    pub fetch_timeout: Duration,
    pub max_body: usize,
    pub cache_ttl: Duration,
    /// Private addresses [`Web::fetch`] may still reach when they are written literally
    /// in a URL. Empty outside tests: nothing public can set it.
    pub allowed_ips: Vec<IpAddr>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            engines: engines::Engine::built_in(),
            engine_interval: Duration::from_secs(1),
            engine_timeout: Duration::from_secs(10),
            searxng_timeout: Duration::from_secs(15),
            fetch_timeout: Duration::from_secs(20),
            max_body: MAX_BODY_BYTES,
            cache_ttl: Duration::from_secs(15 * 60),
            allowed_ips: Vec::new(),
        }
    }
}

impl Web {
    /// `user_agent` names LampixIA to the sites it visits, such as
    /// `LampixIA/0.1.4 (+https://github.com/liljoker06/LampixIA)`.
    pub fn new(user_agent: &str) -> Result<Self> {
        Self::with_config(user_agent, Config::default())
    }

    pub(crate) fn with_config(user_agent: &str, config: Config) -> Result<Self> {
        let search_client =
            reqwest::Client::builder().user_agent(user_agent).connect_timeout(CONNECT_TIMEOUT).build()?;
        let fetch_client = reqwest::Client::builder()
            .user_agent(user_agent)
            // Through a proxy, the guard would only see the proxy's address.
            .no_proxy()
            .dns_resolver(guard::PublicResolver)
            .redirect(guard::redirect_policy(config.allowed_ips.clone(), MAX_REDIRECTS))
            .referer(false)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(config.fetch_timeout)
            .build()?;
        let state = search::State::default();
        Ok(Self { inner: Arc::new(Inner { config, search_client, fetch_client, state }) })
    }

    fn config(&self) -> &Config {
        &self.inner.config
    }
}

impl fmt::Debug for Web {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Web").finish_non_exhaustive()
    }
}

/// Where [`Web::search`] looks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "url")]
pub enum SearchSource {
    /// The built-in metasearch engine.
    #[default]
    BuiltIn,
    /// The user's own SearXNG instance: the address of its search page, such as
    /// `http://localhost:8888/`, with the JSON format enabled in its `settings.yml`.
    /// It may run on this machine or the local network: the user chose it, so the
    /// public-address guard of [`Web::fetch`] does not apply to it.
    Searxng(url::Url),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchOptions {
    /// At most this many results, up to [`MAX_RESULTS`]; 0 means [`DEFAULT_MAX_RESULTS`].
    pub max_results: usize,
    /// The language of the results, such as "en", "fr" or "pt-BR": a hint that the
    /// engines supporting it use to favor pages in that language and region.
    pub language: Option<String>,
    pub source: SearchSource,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self { max_results: DEFAULT_MAX_RESULTS, language: None, source: SearchSource::BuiltIn }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    /// Best first.
    pub results: Vec<SearchResult>,
    /// What each engine did, failures included.
    pub engines: Vec<EngineReport>,
    /// Served from the cache (same search in the last 15 minutes): no engine was asked.
    pub cached: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub title: String,
    /// The page itself: engine redirects decoded, tracking parameters removed.
    pub url: String,
    /// The excerpt the engines show, as plain text; may be empty.
    pub snippet: String,
    /// The engines that returned this page.
    pub engines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineReport {
    pub engine: String,
    pub ok: bool,
    /// Results this engine returned, before deduplication.
    pub count: usize,
    /// Why it failed, written in the language of the moment of the search.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FetchOptions {
    /// Cut the text after this many characters; 0 means [`DEFAULT_MAX_CHARS`].
    pub max_chars: usize,
    /// Write the links of HTML pages as `[text](url)`, so the model can follow them.
    /// Off, only their text is kept: on link-heavy pages (Wikipedia, news, docs) the
    /// URLs are 30 to 55% of the text.
    pub links: bool,
}

impl Default for FetchOptions {
    fn default() -> Self {
        Self { max_chars: DEFAULT_MAX_CHARS, links: true }
    }
}

/// A page read by [`Web::fetch`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    /// Where the page really is, after redirects.
    pub url: String,
    pub title: Option<String>,
    /// The main content as light Markdown (HTML pages), or the text as served.
    pub text: String,
    /// The text was cut at `max_chars`, or the page was larger than [`MAX_BODY_BYTES`].
    pub truncated: bool,
    /// The media type, such as "text/html", without parameters.
    pub content_type: String,
}

/// Errors from search and page reading. Messages are shown to the user (and to the
/// model), in the language of the moment they are displayed.
///
/// `Http` and `SearxngUnreachable` spell out their cause in the message, so they expose
/// no `source()`: printed with `{:#}`, the cause would otherwise appear twice.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The network failed: DNS, connection, TLS…
    Http(reqwest::Error),
    InvalidUrl {
        url: String,
    },
    /// Only `http` and `https` are read.
    Scheme {
        scheme: String,
    },
    /// The destination, or a redirect, is not a public internet address.
    Blocked {
        host: String,
    },
    TooManyRedirects,
    Timeout {
        seconds: u64,
    },
    /// The site answered with an error status.
    Status {
        url: String,
        status: u16,
    },
    /// A kind of file that cannot be read yet (PDF, image, archive…).
    Unsupported {
        content_type: String,
    },
    /// The site answered with a CAPTCHA or a browser check instead of the page.
    BotCheck {
        url: String,
    },
    EmptyQuery,
    /// No built-in search engine answered; each one says why.
    NoEngine {
        reports: Vec<EngineReport>,
    },
    SearxngUnreachable {
        base: String,
        error: reqwest::Error,
    },
    /// SearXNG answers 403 when `json` is missing from `search.formats` in its settings.
    SearxngJsonDisabled {
        base: String,
    },
    /// SearXNG's bot limiter refused the request.
    SearxngLimited {
        base: String,
    },
    SearxngStatus {
        base: String,
        status: u16,
    },
    /// The address answers, but not with SearXNG's JSON.
    NotSearxng {
        base: String,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Http(error) => {
                let chain = error_chain(error);
                tr!("network error: {chain}", "erreur réseau : {chain}", "error de red: {chain}")
            }
            Self::InvalidUrl { url } => tr!(
                "not a web address: {url}",
                "ce n'est pas une adresse web : {url}",
                "no es una dirección web: {url}",
            ),
            Self::Scheme { scheme } => tr!(
                "only http and https addresses can be read, not {scheme}:",
                "seules les adresses http et https peuvent être lues, pas {scheme}:",
                "solo se pueden leer direcciones http y https, no {scheme}:",
            ),
            Self::Blocked { host } => tr!(
                "{host} is not a public internet address: LampixIA only reads public web pages, never this computer, its local network or private addresses",
                "{host} n'est pas une adresse internet publique : LampixIA ne lit que des pages web publiques, jamais cet ordinateur, son réseau local ni des adresses privées",
                "{host} no es una dirección pública de internet: LampixIA solo lee páginas web públicas, nunca este equipo, su red local ni direcciones privadas",
            ),
            Self::TooManyRedirects => {
                let max = MAX_REDIRECTS;
                tr!(
                    "too many redirects (more than {max})",
                    "trop de redirections (plus de {max})",
                    "demasiadas redirecciones (más de {max})",
                )
            }
            Self::Timeout { seconds } => tr!(
                "no complete answer within {seconds} s",
                "pas de réponse complète en {seconds} s",
                "sin respuesta completa en {seconds} s",
            ),
            Self::Status { url, status } => {
                let status = status_text(*status);
                tr!("{url} answered {status}", "{url} a répondu {status}", "{url} respondió {status}")
            }
            Self::Unsupported { content_type } if content_type == "application/pdf" => tr!(
                "PDF documents cannot be read yet: only web pages and text files can",
                "les documents PDF ne peuvent pas encore être lus : seuls les pages web et les fichiers texte le peuvent",
                "los documentos PDF aún no se pueden leer: solo las páginas web y los archivos de texto",
            ),
            Self::Unsupported { content_type } => tr!(
                "this kind of file ({content_type}) cannot be read yet: only web pages and text files can",
                "ce type de fichier ({content_type}) ne peut pas encore être lu : seuls les pages web et les fichiers texte le peuvent",
                "este tipo de archivo ({content_type}) aún no se puede leer: solo las páginas web y los archivos de texto",
            ),
            Self::BotCheck { url } => tr!(
                "{url} asks to prove a human is visiting (CAPTCHA or browser check), which LampixIA does not get around: try another source",
                "{url} demande de prouver qu'un humain visite la page (CAPTCHA ou vérification du navigateur), ce que LampixIA ne contourne pas : essayez une autre source",
                "{url} pide demostrar que la visita una persona (CAPTCHA o comprobación del navegador), algo que LampixIA no elude: prueba otra fuente",
            ),
            Self::EmptyQuery => {
                return f.write_str(pick("the search is empty", "la recherche est vide", "la búsqueda está vacía"));
            }
            Self::NoEngine { reports } => {
                let details = reports
                    .iter()
                    .map(|r| format!("{}{}{}", r.engine, separator(), r.error.as_deref().unwrap_or("?")))
                    .collect::<Vec<_>>()
                    .join("; ");
                tr!(
                    "no search engine answered ({details})",
                    "aucun moteur de recherche n'a répondu ({details})",
                    "ningún motor de búsqueda respondió ({details})",
                )
            }
            Self::SearxngUnreachable { base, error } => {
                let chain = error_chain(error);
                tr!(
                    "SearXNG unreachable at {base}: {chain}",
                    "SearXNG injoignable à {base} : {chain}",
                    "SearXNG inaccesible en {base}: {chain}",
                )
            }
            Self::SearxngJsonDisabled { base } => tr!(
                "SearXNG ({base}) refuses JSON results (403). Enable them in its settings.yml: under `search:`, add `json` to `formats` (for example `formats: [html, json]`), then restart SearXNG.",
                "SearXNG ({base}) refuse les résultats JSON (403). Activez-les dans son settings.yml : sous `search:`, ajoutez `json` à `formats` (par exemple `formats: [html, json]`), puis redémarrez SearXNG.",
                "SearXNG ({base}) rechaza los resultados JSON (403). Actívalos en su settings.yml: en `search:`, añade `json` a `formats` (por ejemplo `formats: [html, json]`) y reinicia SearXNG.",
            ),
            Self::SearxngLimited { base } => tr!(
                "SearXNG ({base}) refuses too many requests (429): its bot limiter blocks LampixIA. On your own instance, set `limiter: false` under `server:` in settings.yml, or add this computer's address to the limiter's pass list.",
                "SearXNG ({base}) refuse les requêtes trop nombreuses (429) : son limiteur anti-robots bloque LampixIA. Sur votre propre instance, mettez `limiter: false` sous `server:` dans settings.yml, ou ajoutez l'adresse de cet ordinateur à la liste autorisée du limiteur.",
                "SearXNG ({base}) rechaza demasiadas solicitudes (429): su limitador antibots bloquea LampixIA. En tu propia instancia, pon `limiter: false` en `server:` en settings.yml, o añade la dirección de este equipo a la lista permitida del limitador.",
            ),
            Self::SearxngStatus { base, status } => {
                let status = status_text(*status);
                tr!(
                    "SearXNG ({base}) answered {status}",
                    "SearXNG ({base}) a répondu {status}",
                    "SearXNG ({base}) respondió {status}",
                )
            }
            Self::NotSearxng { base } => tr!(
                "{base} does not answer like SearXNG: check the address (the page you open to search, such as http://localhost:8888/)",
                "{base} ne répond pas comme SearXNG : vérifiez l'adresse (la page que vous ouvrez pour chercher, par exemple http://localhost:8888/)",
                "{base} no responde como SearXNG: revisa la dirección (la página que abres para buscar, por ejemplo http://localhost:8888/)",
            ),
        };
        f.write_str(&text)
    }
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::Http(error)
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// "404 Not Found", or just the number when it has no standard name.
fn status_text(status: u16) -> String {
    match reqwest::StatusCode::from_u16(status).ok().and_then(|s| s.canonical_reason()) {
        Some(reason) => format!("{status} {reason}"),
        None => status.to_string(),
    }
}

/// Between a message and its cause: ": ", or " : " in French.
fn separator() -> &'static str {
    pick(": ", " : ", ": ")
}

/// "connection refused: …: …": reqwest hides the useful part in the source chain.
pub(crate) fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        // Some layers repeat their cause in their own message.
        if !text.contains(&cause_text) {
            text.push_str(separator());
            text.push_str(&cause_text);
        }
        source = cause.source();
    }
    text
}

/// Collapses runs of whitespace into single spaces and trims: titles, snippets.
pub(crate) fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Cuts `text` after `max` characters (with "…"), on a character boundary.
pub(crate) fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", text[..cut].trim_end()),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use lampix_i18n::{Lang, with_lang};

    use super::*;

    #[test]
    fn messages_follow_the_language() {
        let error = Error::Blocked { host: "192.168.1.1".into() };
        assert!(error.to_string().starts_with("192.168.1.1 is not a public internet address"), "{error}");
        let fr = with_lang(Lang::Fr, || error.to_string());
        assert!(fr.starts_with("192.168.1.1 n'est pas une adresse internet publique"), "{fr}");
        let es = with_lang(Lang::Es, || error.to_string());
        assert!(es.starts_with("192.168.1.1 no es una dirección pública de internet"), "{es}");

        let error = Error::Status { url: "https://example.com/".into(), status: 404 };
        assert_eq!(error.to_string(), "https://example.com/ answered 404 Not Found");
        assert_eq!(with_lang(Lang::Fr, || error.to_string()), "https://example.com/ a répondu 404 Not Found");

        let error = Error::SearxngJsonDisabled { base: "http://localhost:8888/".into() };
        let text = error.to_string();
        assert!(
            text.contains("403") && text.contains("settings.yml") && text.contains("formats: [html, json]"),
            "{text}"
        );
        let fr = with_lang(Lang::Fr, || error.to_string());
        assert!(fr.contains("ajoutez `json` à `formats`"), "{fr}");

        let error = Error::Unsupported { content_type: "application/pdf".into() };
        assert!(error.to_string().starts_with("PDF documents cannot be read yet"), "{error}");
        let error = Error::Unsupported { content_type: "image/png".into() };
        assert!(error.to_string().contains("(image/png)"), "{error}");
    }

    #[test]
    fn no_engine_lists_every_reason() {
        let reports = vec![
            EngineReport { engine: "duckduckgo".into(), ok: false, count: 0, error: Some("CAPTCHA".into()) },
            EngineReport { engine: "mwmbl".into(), ok: false, count: 0, error: Some("timeout".into()) },
        ];
        let error = Error::NoEngine { reports };
        assert_eq!(error.to_string(), "no search engine answered (duckduckgo: CAPTCHA; mwmbl: timeout)");
        let fr = with_lang(Lang::Fr, || error.to_string());
        assert_eq!(fr, "aucun moteur de recherche n'a répondu (duckduckgo : CAPTCHA; mwmbl : timeout)");
    }

    #[test]
    fn options_have_useful_defaults_and_read_partial_json() {
        let options: SearchOptions = serde_json::from_str(r#"{"language":"fr"}"#).unwrap();
        assert_eq!(options.max_results, DEFAULT_MAX_RESULTS);
        assert_eq!(options.source, SearchSource::BuiltIn);
        let options: SearchOptions =
            serde_json::from_str(r#"{"source":{"kind":"searxng","url":"http://localhost:8888/"}}"#).unwrap();
        assert_eq!(options.source, SearchSource::Searxng(url::Url::parse("http://localhost:8888/").unwrap()));
        let builtin = serde_json::to_value(SearchSource::BuiltIn).unwrap();
        assert_eq!(builtin, serde_json::json!({ "kind": "builtIn" }));
        let fetch: FetchOptions = serde_json::from_str("{}").unwrap();
        assert_eq!(fetch, FetchOptions { max_chars: DEFAULT_MAX_CHARS, links: true });
        let fetch: FetchOptions = serde_json::from_str(r#"{"maxChars": 8000, "links": false}"#).unwrap();
        assert_eq!(fetch, FetchOptions { max_chars: 8000, links: false });
    }

    /// The app keeps one `Web` in its state and awaits these in async commands.
    #[test]
    fn web_is_shareable_and_its_futures_are_send() {
        fn shareable<T: Send + Sync + Clone + 'static>() {}
        fn send<T: Send>(_: T) {}
        shareable::<Web>();
        let web = Web::new("LampixIA-tests").unwrap();
        let base = url::Url::parse("http://localhost:8888/").unwrap();
        send(web.search("q", &SearchOptions::default()));
        send(web.fetch("https://example.com/", &FetchOptions::default()));
        send(web.check_searxng(&base));
        fn error<T: std::error::Error + Send + Sync + 'static>() {}
        error::<Error>();
    }

    #[test]
    fn shorten_cuts_on_characters() {
        assert_eq!(shorten("héllo wörld", 5), "héllo…");
        assert_eq!(shorten("短い", 5), "短い");
        assert_eq!(squash("  a \n\t b  "), "a b");
    }
}
