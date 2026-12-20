//! The tools the model can call while it answers: `web_search` and `fetch_url`.
//!
//! Each call becomes a [`ToolStep`] the UI shows (what was searched or read, and
//! the pages found), and a text result sent back to the model.

use std::fmt::Write as _;

use lampix_core::{Source, StepStatus, ToolStep};
use lampix_i18n::tr;
use lampix_inference::{ToolCall, ToolSpec};
use lampix_web::{FetchOptions, SearchOptions, SearchSource, Web};
use serde::Deserialize;

pub const WEB_SEARCH: &str = "web_search";
pub const FETCH_URL: &str = "fetch_url";

/// Results given to the model for one search.
const MAX_RESULTS: usize = 8;

/// Pages keep their links (so the model can follow them) from this size on.
const LINKS_FROM_CHARS: usize = 12_000;

/// The tools offered to the model when the web is on.
pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: WEB_SEARCH.into(),
            description: "Search the web. Returns the title, address and an extract of the best \
                          results. Use it for recent events, current versions, documentation, \
                          prices, or any fact you are not sure of."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "What to search for, as you would type it in a search engine." }
                },
                "required": ["query"]
            }),
        },
        ToolSpec {
            name: FETCH_URL.into(),
            description: "Read a web page (http or https) and return its main text. Use it on \
                          the addresses found by web_search to get the details before answering."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "The full address of the page, starting with http:// or https://." }
                },
                "required": ["url"]
            }),
        },
    ]
}

#[derive(Deserialize)]
struct SearchArgs {
    query: String,
}

#[derive(Deserialize)]
struct FetchArgs {
    url: String,
}

/// What the app needs to run a call.
pub struct Toolbox<'a> {
    pub web: &'a Web,
    pub source: SearchSource,
    /// The most text one page may add to the conversation, sized to the model's context.
    pub page_chars: usize,
}

/// The step shown while a call runs, before its result is known.
pub fn start(call: &ToolCall) -> ToolStep {
    let input = match call.name.as_str() {
        WEB_SEARCH => parse::<SearchArgs>(&call.arguments).map(|a| a.query).unwrap_or_default(),
        FETCH_URL => parse::<FetchArgs>(&call.arguments).map(|a| a.url).unwrap_or_default(),
        _ => String::new(),
    };
    ToolStep {
        id: call.id.clone(),
        tool: call.name.clone(),
        input,
        status: StepStatus::Running,
        sources: Vec::new(),
        error: None,
    }
}

/// Runs the call, completes its step and returns the text for the model.
pub async fn run(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> String {
    let result = match call.name.as_str() {
        WEB_SEARCH => search(toolbox, call, step).await,
        FETCH_URL => fetch(toolbox, call, step).await,
        other => Err(tr!(
            "There is no tool named \"{other}\".",
            "Il n'y a pas d'outil nommé « {other} ».",
            "No hay ninguna herramienta llamada «{other}».",
        )),
    };
    match result {
        Ok(text) => {
            step.status = StepStatus::Done;
            text
        }
        Err(error) => {
            step.status = StepStatus::Failed;
            step.error = Some(error.clone());
            // The model reads it too: it can try another query or another page.
            format!("Error: {error}")
        }
    }
}

async fn search(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<String, String> {
    let args: SearchArgs = parse(&call.arguments)?;
    let query = args.query.trim();
    if query.is_empty() {
        return Err(invalid_arguments(&call.arguments));
    }
    let options = SearchOptions {
        max_results: MAX_RESULTS,
        language: Some(lampix_i18n::lang().code().to_owned()),
        source: toolbox.source.clone(),
    };
    let found = toolbox.web.search(query, &options).await.map_err(|error| error.to_string())?;
    step.sources = found.results.iter().map(|r| Source { title: r.title.clone(), url: r.url.clone() }).collect();
    Ok(format_results(query, &found.results))
}

async fn fetch(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<String, String> {
    let args: FetchArgs = parse(&call.arguments)?;
    let url = args.url.trim();
    if url.is_empty() {
        return Err(invalid_arguments(&call.arguments));
    }
    let page = toolbox
        .web
        .fetch(
            url,
            // Links take a third to a half of a page's text: a small context keeps the words.
            &FetchOptions { max_chars: toolbox.page_chars, links: toolbox.page_chars >= LINKS_FROM_CHARS },
        )
        .await
        .map_err(|error| error.to_string())?;
    step.sources = vec![Source { title: page.title.clone().unwrap_or_else(|| page.url.clone()), url: page.url.clone() }];
    Ok(format_page(&page))
}

fn format_results(query: &str, results: &[lampix_web::SearchResult]) -> String {
    if results.is_empty() {
        return format!("No results for \"{query}\". Try other words.");
    }
    let mut text = format!("Results for \"{query}\":\n");
    for (rank, result) in results.iter().enumerate() {
        let _ = write!(text, "\n[{}] {}\n{}\n", rank + 1, result.title, result.url);
        if !result.snippet.trim().is_empty() {
            let _ = writeln!(text, "{}", result.snippet.trim());
        }
    }
    text
}

fn format_page(page: &lampix_web::Page) -> String {
    let mut text = String::new();
    if let Some(title) = &page.title {
        let _ = writeln!(text, "Title: {title}");
    }
    let _ = writeln!(text, "Address: {}\n", page.url);
    text.push_str(page.text.trim());
    if page.truncated {
        text.push_str("\n\n[The page is longer: only its beginning is shown.]");
    }
    text
}

fn parse<T: for<'de> Deserialize<'de>>(arguments: &str) -> Result<T, String> {
    serde_json::from_str(arguments).map_err(|_| invalid_arguments(arguments))
}

fn invalid_arguments(arguments: &str) -> String {
    tr!(
        "The tool was called with arguments it doesn't understand: {arguments}",
        "L'outil a été appelé avec des arguments qu'il ne comprend pas : {arguments}",
        "La herramienta se llamó con argumentos que no entiende: {arguments}",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, arguments: &str) -> ToolCall {
        ToolCall { id: "call_0".into(), name: name.into(), arguments: arguments.into() }
    }

    #[test]
    fn steps_show_the_query_or_the_address() {
        assert_eq!(start(&call(WEB_SEARCH, r#"{"query":"rust 2026"}"#)).input, "rust 2026");
        assert_eq!(start(&call(FETCH_URL, r#"{"url":"https://example.org"}"#)).input, "https://example.org");
        let broken = start(&call(WEB_SEARCH, "{not json"));
        assert_eq!((broken.input.as_str(), broken.status), ("", StepStatus::Running));
    }

    #[test]
    fn specs_describe_both_tools() {
        let names: Vec<_> = specs().into_iter().map(|spec| spec.name).collect();
        assert_eq!(names, [WEB_SEARCH, FETCH_URL]);
    }

    #[test]
    fn results_are_numbered_for_the_model() {
        let results = vec![lampix_web::SearchResult {
            title: "Rust 1.92".into(),
            url: "https://blog.rust-lang.org/".into(),
            snippet: "Released today.".into(),
            engines: vec!["mojeek".into()],
        }];
        let text = format_results("rust release", &results);
        assert!(text.contains("[1] Rust 1.92\nhttps://blog.rust-lang.org/\nReleased today."), "{text}");
        assert!(format_results("nothing", &[]).starts_with("No results"));
    }
}
