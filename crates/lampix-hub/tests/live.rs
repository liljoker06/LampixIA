//! Against the real Hugging Face API. Ignored by default (network):
//! `cargo test -p lampix-hub --test live -- --ignored --nocapture`

use lampix_hardware::{Device, Hardware};
use lampix_hub::{FitInput, SearchQuery, SortBy, estimate, model_detail, search};

#[tokio::test]
#[ignore = "needs network"]
async fn trending_models_have_variants_and_a_readable_header() {
    let client = reqwest::Client::builder().user_agent("LampixIA-tests").build().unwrap();
    let results = search(&client, &SearchQuery { text: String::new(), sort: SortBy::Trending, limit: 5 })
        .await
        .unwrap();
    assert!(!results.is_empty());
    for r in &results {
        println!("{} · {:?} params · {} downloads", r.id, r.params, r.downloads);
    }

    let detail = model_detail(&client, &results[0].id).await.unwrap();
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
        println!("{:>14} {:>6.1} Go → {:?} (GPU {:.0} %)", v.quant, v.size as f64 / 1e9, fit.verdict, fit.gpu_share * 100.0);
    }
}

#[tokio::test]
#[ignore = "needs network"]
async fn text_search_finds_models() {
    let client = reqwest::Client::builder().user_agent("LampixIA-tests").build().unwrap();
    let results =
        search(&client, &SearchQuery { text: "coder".into(), sort: SortBy::Downloads, limit: 3 }).await.unwrap();
    assert!(results.iter().all(|r| r.id.to_lowercase().contains("coder")), "{results:?}");
}
