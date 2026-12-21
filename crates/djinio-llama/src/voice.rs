//! Runs `whisper-server` on a Whisper model, and asks it what was said. The process belongs to
//! the `VoiceServer` value and dies with it. The sound goes to it through this computer's own
//! network address, and is written nowhere.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use djinio_i18n::tr;
use serde::Deserialize;

use crate::{
    Error, InstalledBuild, Result,
    server::{Engine, free_port, log_tail, spawn_in},
    whisper::{NAME, VOICE_DETECTOR},
};

const LOADING: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(60);
/// The very first time on a new NVIDIA card, its driver prepares the engine for it: about a
/// minute.
const ANSWER: Duration = Duration::from_secs(300);
/// What Whisper hears at once is 1500 steps long: 30 seconds.
const STEPS: usize = 1500;
const RATE: usize = 16_000;

#[derive(Debug, Clone)]
pub struct VoiceSetup {
    pub model: PathBuf,
    /// Whether to use the graphics card, when the build can.
    pub on_gpu: bool,
    pub threads: usize,
}

/// The command line. The files are named from their own folder: on Windows, this server can't
/// read a path with an accent in it.
fn arguments(setup: &VoiceSetup, detector: bool, backend: &str, port: u16, key: &str) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["-m".into(), setup.model.file_name().unwrap_or_default().into()];
    let (port, prefix, threads) = (port.to_string(), format!("/{key}"), setup.threads.max(1).to_string());
    args.extend(["--host", "127.0.0.1", "--port", &port, "--request-path", &prefix, "-t", &threads].map(OsString::from));
    if detector {
        args.extend(["--vad", "--vad-model", VOICE_DETECTOR.path].map(OsString::from));
    }
    if !setup.on_gpu && backend != "cpu" {
        args.push("--no-gpu".into());
    }
    args
}

pub struct VoiceServer {
    engine: Engine,
    scribe: Scribe,
    log_path: PathBuf,
}

impl VoiceServer {
    /// Starts the server and waits until the model is in memory.
    pub async fn start(build: &InstalledBuild, setup: VoiceSetup, log_path: &Path) -> Result<Self> {
        let folder = setup.model.parent().filter(|_| setup.model.is_file()).ok_or_else(|| {
            let path = setup.model.display();
            Error::Invalid(tr!("file not found: {path}", "fichier introuvable : {path}", "archivo no encontrado: {path}"))
        })?;
        let port = free_port()?;
        // In every address: a web page that finds the port gets nothing out of this server.
        let key = djinio_core::new_id();
        let detector = folder.join(VOICE_DETECTOR.path).is_file();
        let args = arguments(&setup, detector, &build.backend, port, &key);
        let engine = spawn_in(folder, build, &args, &[], log_path)?;
        let http = reqwest::Client::builder().no_proxy().timeout(ANSWER).build()?;
        let slow = !setup.on_gpu || build.backend == "cpu";
        let scribe = Scribe { http, base: format!("http://127.0.0.1:{port}/{key}"), slow };
        let mut server = Self { engine, scribe, log_path: log_path.to_owned() };
        server.wait_ready().await?;
        Ok(server)
    }

    async fn wait_ready(&mut self) -> Result<()> {
        let started = Instant::now();
        let url = format!("{}/health", self.scribe.base);
        loop {
            if let Some(status) = self.engine.ended() {
                let log = log_tail(&self.log_path);
                return Err(Error::ServerExited { engine: NAME, status: status.to_string(), log });
            }
            let asked = self.scribe.http.get(&url).timeout(Duration::from_secs(2)).send().await;
            if asked.is_ok_and(|answer| answer.status().is_success()) {
                return Ok(());
            }
            if started.elapsed() > LOADING {
                self.engine.kill();
                let log = log_tail(&self.log_path);
                return Err(Error::ServerTimeout { engine: NAME, seconds: LOADING.as_secs(), log });
            }
            tokio::time::sleep(POLL).await;
        }
    }

    /// What asks this server, while the server itself is kept elsewhere.
    pub fn scribe(&self) -> Scribe {
        self.scribe.clone()
    }

    pub fn is_alive(&mut self) -> bool {
        self.engine.is_alive()
    }

    pub async fn stop(self) -> Result<()> {
        self.engine.end(NAME).await
    }
}

/// Asks a server what was said.
#[derive(Clone)]
pub struct Scribe {
    http: reqwest::Client,
    base: String,
    /// It runs on the processor.
    slow: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Written {
    pub text: String,
    /// The language it heard, when it was not told: "french".
    #[serde(default)]
    pub language: Option<String>,
}

impl Scribe {
    /// What is said in `sound` (one channel, 16 kHz). `language`: its code ("fr"), or `None`
    /// for Whisper to find out. `hint`: what was written just before, and words to expect.
    /// Dropped before its end, it stops the work too.
    pub async fn write(&self, sound: &[f32], language: Option<&str>, hint: &str) -> Result<Written> {
        // Only the long answer says which language it was.
        let format = if language.is_some() { "json" } else { "verbose_json" };
        let fields = [("response_format", format), ("language", language.unwrap_or("auto")), ("prompt", hint)];
        self.ask(sound, &fields).await
    }

    /// Gets the engine ready, which can take a minute the first time: better now than when the
    /// user speaks.
    pub async fn warm_up(&self) -> Result<()> {
        // A hum, and nothing to tell that nobody speaks: it has to listen to it.
        let hum: Vec<f32> = (0..RATE * 2).map(|i| 0.05 * (i as f32 * 0.07).sin()).collect();
        self.ask(&hum, &[("response_format", "json"), ("language", "en"), ("vad", "false")]).await.map(|_| ())
    }

    async fn ask(&self, sound: &[f32], fields: &[(&str, &str)]) -> Result<Written> {
        let context = context(sound.len(), self.slow).to_string();
        let mut all = vec![
            ("temperature", "0"),
            ("no_language_probabilities", "true"),
            ("suppress_nst", "true"),
            // When in doubt it would try up to five more times, with words drawn at random: slow,
            // and it makes things up.
            ("temperature_inc", "0"),
            // Not needed, and it writes sooner without them.
            ("no_timestamps", "true"),
            // Around each piece of voice it finds: with less, the first word goes missing.
            ("vad_speech_pad_ms", "200"),
            ("audio_ctx", context.as_str()),
        ];
        all.extend(fields);
        let boundary = format!("djinio-{}", djinio_core::new_id());
        let body = form(&boundary, &all, &wav(sound));
        let failed = |reason: String| Error::Dictation(reason);
        let answer = self
            .http
            .post(format!("{}/inference", self.base))
            .header("content-type", format!("multipart/form-data; boundary={boundary}"))
            .body(body)
            .send()
            .await
            .map_err(|error| failed(crate::error_chain(&error)))?;
        let status = answer.status();
        let text = answer.text().await.map_err(|error| failed(crate::error_chain(&error)))?;
        if !status.is_success() {
            return Err(failed(format!("{status} {}", text.trim())));
        }
        serde_json::from_str(&text).map_err(|error| failed(error.to_string()))
    }
}

/// How much of the 30 seconds it listens to: all of it, unless the processor does the work. It
/// then goes several times faster on a short clip, for hardly less accuracy.
fn context(samples: usize, slow: bool) -> usize {
    let needed = samples * STEPS / (30 * RATE) + 128;
    if slow && needed < STEPS { needed.next_multiple_of(64).clamp(512, STEPS) } else { 0 }
}

fn form(boundary: &str, fields: &[(&str, &str)], file: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(file.len() + 1024);
    for (name, value) in fields {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes(),
        );
    }
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(file);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// A WAV file in memory. Never shorter than a second: Whisper ignores less.
fn wav(sound: &[f32]) -> Vec<u8> {
    let count = sound.len().max(RATE * 11 / 10);
    let (rate, bytes) = (RATE as u32, 2 * count as u32);
    let mut file = Vec::with_capacity(44 + 2 * count);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + bytes).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    // Plain samples, one channel.
    file.extend_from_slice(&[1, 0, 1, 0]);
    file.extend_from_slice(&rate.to_le_bytes());
    file.extend_from_slice(&(2 * rate).to_le_bytes());
    file.extend_from_slice(&[2, 0, 16, 0]);
    file.extend_from_slice(b"data");
    file.extend_from_slice(&bytes.to_le_bytes());
    for sample in sound.iter().copied().chain(std::iter::repeat_n(0.0, count - sound.len())) {
        file.extend_from_slice(&((sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16).to_le_bytes());
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_are_named_from_their_folder_and_the_addresses_are_secret() {
        let line = |on_gpu, detector, backend| {
            let model = Path::new("Modèles").join("whisper").join("ggml-small-q5_1.bin");
            let setup = VoiceSetup { model, on_gpu, threads: 8 };
            let args = arguments(&setup, detector, backend, 8123, "a-key");
            args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
        };
        let common = "-m ggml-small-q5_1.bin --host 127.0.0.1 --port 8123 --request-path /a-key -t 8";
        let vad = "--vad --vad-model ggml-silero-v6.2.0.bin";
        assert_eq!(line(true, true, "cuda"), format!("{common} {vad}"));
        assert_eq!(line(false, true, "cuda"), format!("{common} {vad} --no-gpu"));
        assert_eq!(line(false, false, "cpu"), common);
    }

    #[test]
    fn a_short_clip_is_padded_and_a_loud_one_is_kept_in_bounds() {
        let file = wav(&[0.0, 0.5, -0.5, 3.0]);
        assert_eq!(file.len(), 44 + 2 * 17_600);
        assert_eq!((&file[..4], &file[8..16], &file[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
        let sample = |i: usize| i16::from_le_bytes([file[44 + 2 * i], file[45 + 2 * i]]);
        assert_eq!([sample(0), sample(1), sample(2), sample(3), sample(4)], [0, 16_383, -16_383, i16::MAX, 0]);
        assert_eq!(wav(&vec![0.1; 32_000]).len(), 44 + 64_000);
    }

    #[test]
    fn the_processor_listens_to_no_more_than_it_has_to() {
        assert_eq!(context(5 * RATE, false), 0, "all of it");
        assert_eq!(context(2 * RATE, true), 512);
        assert_eq!(context(15 * RATE, true), 896);
        assert_eq!(context(28 * RATE, true), 0);
    }

    #[test]
    fn the_language_is_only_told_when_it_was_asked() {
        let read = |text: &str| serde_json::from_str::<Written>(text).unwrap();
        assert_eq!(read(r#"{"text":" Oui.\n"}"#), Written { text: " Oui.\n".into(), language: None });
        let long = r#"{"task":"transcribe","language":"french","duration":1.1,"text":" Oui.","segments":[{"id":0}]}"#;
        assert_eq!(read(long).language.as_deref(), Some("french"));
    }

    #[test]
    fn the_form_holds_the_fields_then_the_sound() {
        let body = form("b", &[("language", "fr"), ("prompt", "Voilà \"tout\"")], b"RIFF");
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with("--b\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nfr\r\n--b\r\n"));
        assert!(text.contains("name=\"prompt\"\r\n\r\nVoilà \"tout\"\r\n"));
        assert!(text.ends_with("Content-Type: audio/wav\r\n\r\nRIFF\r\n--b--\r\n"));
    }
}
