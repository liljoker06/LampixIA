//! End-to-end on the real network and this machine (downloads ~140 MB):
//! `cargo test -p djinio-llama --test live -- --ignored --nocapture`
//!
//! Everything goes to `target/llama-e2e/` and is removed afterwards. Installs the
//! CPU build, runs a tiny model on the CPU; then, when the machine has a GPU,
//! the Vulkan build, on the GPU and again with `Device::Cpu` (the GPU must stay idle).

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use djinio_core::{Cancel, Progress};
use djinio_hardware::{Device, Hardware};
use djinio_llama::{InstalledBuild, Library, LlamaCpp, LlamaServer, LocalModel, ServerOptions};

const REPO: &str = "bartowski/SmolLM2-135M-Instruct-GGUF";
const QUANT: &str = "Q4_K_M";

fn work_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/llama-e2e")
}

async fn chat(server: &LlamaServer) -> String {
    let body = serde_json::json!({
        "model": server.options().alias,
        "messages": [{ "role": "user", "content": "Say hello in one word." }],
        "max_tokens": 16,
    });
    let response: serde_json::Value = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("{}/chat/completions", server.base_url()))
        .json(&body)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    response["choices"][0]["message"]["content"].as_str().unwrap_or_default().trim().to_owned()
}

/// Starts, chats, stops; returns the server log.
async fn run(build: &InstalledBuild, model: &LocalModel, device: Device, log: &Path) -> String {
    let options = ServerOptions {
        model_path: model.path.clone(),
        alias: "smollm2".into(),
        context: 2048,
        device,
        gpu_layers: None,
        threads: None,
        eyes: None,
    };
    let started = Instant::now();
    let server = LlamaServer::start(build, options, log).await.unwrap();
    let ready = started.elapsed();
    let started = Instant::now();
    let answer = chat(&server).await;
    eprintln!(
        "[{} {device:?}] ready in {ready:.1?}, -ngl {}, answer in {:.1?}: {answer:?}",
        build.variant,
        server.gpu_layers(),
        started.elapsed()
    );
    server.stop().await.unwrap();
    std::fs::read_to_string(log).unwrap()
}

fn offload_lines(log: &str) -> Vec<&str> {
    log.lines()
        .filter(|l| {
            l.contains("offloaded")
                || l.contains("model buffer size")
                || l.contains("KV buffer size")
                || l.contains("compute buffer size")
                || l.contains("using device")
        })
        .collect()
}

/// A GPU buffer (`Vulkan0 model buffer`, `CUDA0 KV buffer`), a GPU device in use, or layers offloaded.
fn uses_gpu(log: &str) -> bool {
    offload_lines(log).iter().any(|l| {
        let gpu = ["Vulkan0", "Vulkan1", "CUDA0", "CUDA1"].iter().any(|d| l.contains(d));
        gpu || (l.contains("offloaded") && l.contains(" layers to GPU") && !l.contains("offloaded 0/"))
    })
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "network: downloads llama.cpp and a small model"]
async fn install_run_on_cpu_and_gpu() {
    let dir = work_dir();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let client = reqwest::Client::new();
    let hw = Hardware::detect();
    let progress = |_: Progress| {};
    let cancel = Cancel::default();

    let llama = LlamaCpp::new(client.clone(), &dir);
    let builds = llama.variants(&hw).await.unwrap();
    eprintln!("release {}:", builds.tag);
    for v in &builds.variants {
        eprintln!("  {:<18} {:>5} MB recommended={} {}", v.id, v.size >> 20, v.recommended, v.note.as_deref().unwrap_or(""));
    }

    let started = Instant::now();
    let cpu_build = llama.install(Some("cpu"), &hw, &progress, &cancel).await.unwrap();
    eprintln!("cpu build installed in {:.1?}", started.elapsed());

    let started = Instant::now();
    let detail = djinio_hub::model_detail(&client, REPO, None).await.unwrap();
    let variant = detail.variants.iter().find(|v| v.quant == QUANT).expect("quant exists");
    let library = Library::new(&dir);
    let model = library
        .install(&client, &detail.summary, variant, detail.meta.as_ref(), None, &progress, &cancel)
        .await
        .unwrap();
    eprintln!("model {} ({} MB) downloaded in {:.1?}", model.id, model.size >> 20, started.elapsed());
    assert_eq!(library.list().unwrap(), vec![model.clone()]);

    let log = run(&cpu_build, &model, Device::Cpu, &dir.join("logs").join("cpu.log")).await;
    eprintln!("CPU run on the CPU build:\n  {}", offload_lines(&log).join("\n  "));
    assert!(offload_lines(&log).iter().any(|l| l.contains("offloaded 0/")), "log too quiet to check");
    assert!(!uses_gpu(&log), "CPU build used a GPU:\n{}", offload_lines(&log).join("\n"));

    if hw.main_gpu().is_some() && builds.variants.iter().any(|v| v.id == "vulkan") {
        let started = Instant::now();
        let vulkan = llama.install(Some("vulkan"), &hw, &progress, &cancel).await.unwrap();
        eprintln!("vulkan build installed in {:.1?}", started.elapsed());
        assert!(!cpu_build.dir.exists(), "previous build pruned");

        let log = run(&vulkan, &model, Device::Gpu, &dir.join("logs").join("gpu.log")).await;
        eprintln!("GPU run on the Vulkan build:\n  {}", offload_lines(&log).join("\n  "));
        assert!(uses_gpu(&log), "GPU mode did not offload");

        let log = run(&vulkan, &model, Device::Cpu, &dir.join("logs").join("vulkan-cpu.log")).await;
        eprintln!("CPU run on the Vulkan build:\n  {}", offload_lines(&log).join("\n  "));
        assert!(!uses_gpu(&log), "Device::Cpu touched the GPU");
    }

    library.delete(&model.id).unwrap();
    llama.uninstall().await.unwrap();
    assert!(llama.installed().is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A gated GGUF repository (Google's Gemma terms must be accepted first).
const GATED_REPO: &str = "google/gemma-3-1b-it-qat-q4_0-gguf";

#[tokio::test]
#[ignore = "network: asks Hugging Face for a gated file (downloads nothing)"]
async fn gated_model_without_a_token_is_explained() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/llama-gated");
    let _ = std::fs::remove_dir_all(&dir);
    let client = reqwest::Client::new();
    let detail = djinio_hub::model_detail(&client, GATED_REPO, None).await.unwrap();
    assert!(detail.summary.gated, "{GATED_REPO} is no longer gated");
    let variant = &detail.variants[0];

    let library = Library::new(&dir);
    let progress = |_: Progress| {};
    let error = library
        .install(&client, &detail.summary, variant, detail.meta.as_ref(), None, &progress, &Cancel::default())
        .await
        .unwrap_err();
    eprintln!("{error}");
    assert!(
        matches!(&error, djinio_llama::Error::Hub(djinio_hub::Error::Gated { repo, with_token: false }) if repo == GATED_REPO),
        "{error:?}"
    );
    assert!(library.list().unwrap().is_empty());
    library.delete(&Library::id_for(GATED_REPO, &variant.quant)).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
