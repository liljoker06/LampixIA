//! Against the real Hugging Face API. Ignored by default (network):
//! `cargo test -p djinio-hub --test live -- --ignored --nocapture`

use djinio_hardware::{Device, Hardware};
use djinio_hub::{Error, FitInput, ModelKind, SearchQuery, SortBy, authorize, check_access, estimate, fetch_logo, file_url, logo_url, model_detail, search};

#[tokio::test]
#[ignore = "needs network"]
async fn trending_models_have_variants_and_a_readable_header() {
    let client = reqwest::Client::builder().user_agent("Djinio-tests").build().unwrap();
    let results = search(&client, &SearchQuery { text: String::new(), sort: SortBy::Trending, ..Default::default() }, None)
        .await
        .unwrap()
        .models;
    assert!(!results.is_empty());
    for r in results.iter().take(5) {
        println!("{} · {:?} params · {} downloads", r.id, r.params, r.downloads);
    }

    let detail = model_detail(&client, &results[0].id, None).await.unwrap();
    assert!(!detail.variants.is_empty(), "no GGUF variant in {}", detail.summary.id);
    let meta = detail.meta.expect("GGUF header readable");
    println!("{meta:?}");
    assert!(meta.block_count.is_some());

    let hw = Hardware::detect();
    for v in &detail.variants {
        let fit = estimate(
            &hw,
            &FitInput { weights: v.size, meta: Some(&meta), params: detail.summary.params, context: 8192, device: Device::Auto },
        );
        println!("{:>14} {:>6.1} GB → {:?} (GPU {:.0}%)", v.quant, v.size as f64 / 1e9, fit.verdict, fit.gpu_share * 100.0);
    }
}

#[tokio::test]
#[ignore = "needs network"]
async fn pages_follow_one_another() {
    let client = reqwest::Client::builder().user_agent("Djinio-tests").build().unwrap();
    for kind in [ModelKind::Text, ModelKind::Image] {
        let first = search(&client, &SearchQuery { kind, ..Default::default() }, None).await.unwrap();
        assert!(first.next.is_some());
        let second = search(&client, &SearchQuery { kind, after: first.next, ..Default::default() }, None).await.unwrap();
        println!("{kind:?}: {} then {}", first.models.len(), second.models.len());
        let again = second.models.iter().filter(|m| first.models.iter().any(|f| f.id == m.id)).count();
        assert!(!second.models.is_empty() && again * 10 <= second.models.len(), "{again} came twice");
    }
}

#[tokio::test]
#[ignore = "needs network"]
async fn makers_have_logos() {
    let client = reqwest::Client::builder().user_agent("Djinio-tests").build().unwrap();
    let url = logo_url(&client, "Qwen").await.unwrap().expect("Qwen has a logo");
    assert!(!fetch_logo(&client, &url).await.unwrap().expect("a picture").bytes.is_empty());
    assert_eq!(logo_url(&client, "bartowski").await.unwrap(), None, "a person, not an organization");
}

#[tokio::test]
#[ignore = "needs network"]
async fn text_search_finds_models() {
    let client = reqwest::Client::builder().user_agent("Djinio-tests").build().unwrap();
    let results =
        search(&client, &SearchQuery { text: "coder".into(), sort: SortBy::Downloads, ..Default::default() }, None)
            .await
            .unwrap()
            .models;
    assert!(results.iter().all(|r| r.id.to_lowercase().contains("coder")), "{results:?}");
}

/// A gated GGUF repository (Google's Gemma terms must be accepted first).
const GATED_REPO: &str = "google/gemma-3-1b-it-qat-q4_0-gguf";

#[tokio::test]
#[ignore = "needs network"]
async fn gated_repo_shows_its_page_but_not_its_files_anonymously() {
    let client = reqwest::Client::builder().user_agent("Djinio-tests").build().unwrap();

    // The page is public: variants and sizes, but the header stays unknown.
    let detail = model_detail(&client, GATED_REPO, None).await.unwrap();
    assert!(detail.summary.gated, "{GATED_REPO} is no longer gated");
    assert!(!detail.variants.is_empty());
    assert!(detail.meta.is_none());

    // The files are not.
    let path = &detail.variants[0].files[0].path;
    let url = file_url(GATED_REPO, path);
    let response = authorize(client.get(&url), &url, None).header("Range", "bytes=0-15").send().await.unwrap();
    let error = check_access(response, GATED_REPO, false).await.unwrap_err();
    assert!(matches!(&error, Error::Gated { repo, with_token: false } if repo == GATED_REPO), "{error:?}");
    println!("{error}");
}
