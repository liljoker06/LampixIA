//! What a model has to do in its test, and how each answer is checked.
//!
//! The model gets the same instructions and the same file tools as in a thread, on a small
//! project made for the occasion in a temporary folder. Every check reads a fact (a number in the
//! answer, the text of a file): no other model judges, so the same answer always gets the same mark.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use djinio_core::{Mode, Project, PromptContext, local_now, new_id, now_ms, system_prompt};
use djinio_i18n::{Lang, lang, pick, tr};
use djinio_inference::{ChatEvent, ChatMessage, ChatOptions, Endpoint, Error, Thinking, ToolCall};
use djinio_knowledge::Knowledge;
use djinio_web::{SearchSource, Web};
use serde::{Deserialize, Serialize};

use crate::{
    runner,
    tools::{self, Toolbox, Toolsets, files},
};

/// The longest one exercise may take: a model that needs more is too slow to be of use.
const TIME_LIMIT: Duration = Duration::from_secs(120);
/// A server may read the model from the disk before its first word.
const LOAD_LIMIT: Duration = Duration::from_secs(300);
/// Enough to look around, read, change and check; a model that needs more goes in circles.
const MAX_ROUNDS: usize = 10;
/// The longest text of one round, in tokens: a model that repeats itself must stop.
const MAX_TOKENS: u32 = 1_200;
/// Below this many tokens a second, the file exercises would only make the user wait.
const TOO_SLOW: f32 = 1.5;
/// Faster than this, there is no need to make sure of the pace.
const FAST: f32 = 25.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Exercise {
    /// Explain something in the user's language.
    Talk,
    /// Find a fact in a file.
    Read,
    /// Make the change asked for in a file, and nothing else.
    Edit,
    /// Find what to change without being told where.
    Find,
    /// Leave the tools alone when they are of no use.
    Restraint,
}

/// Why an exercise was missed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Miss {
    /// The answer, or the file, is not what was asked for.
    Wrong,
    OtherLanguage,
    /// The model or its server takes no tools at all.
    NoTools,
    /// It answered without the tools it needed.
    NoCall,
    /// It called tools in a way that can't be understood.
    BadCall,
    /// It called tools for nothing.
    NeedlessCall,
    /// It went on and on.
    Endless,
    TooSlow,
    /// The instructions alone fill its context.
    ContextTooShort,
    ServerError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Score {
    pub exercise: Exercise,
    /// `None`: passed.
    pub miss: Option<Miss>,
}

/// What the test measured.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Measures {
    /// Tokens written per second.
    pub pace: Option<f32>,
    /// From a question on a project to the first word, in milliseconds.
    pub wait_ms: Option<u64>,
    pub scores: Vec<Score>,
}

/// The model under test, and what its tools need.
pub struct Lab<'a> {
    pub http: &'a reqwest::Client,
    pub endpoint: &'a Endpoint,
    pub model: &'a str,
    pub window: Option<u32>,
    pub web: &'a Web,
    pub knowledge: &'a Knowledge,
}

/// Runs every exercise. An error means the server could not be used at all: there is nothing to
/// say of the model then.
pub async fn run(lab: &Lab<'_>, mut step: impl FnMut(String)) -> anyhow::Result<Measures> {
    let mut measures = Measures::default();
    step(tr!("Waking the model up…", "Réveil du modèle…", "Despertando el modelo…"));
    lab.wake().await?;

    step(tr!("1 of 5: a conversation", "1 sur 5 : une conversation", "1 de 5: una conversación"));
    let (pace, miss) = lab.talk(400).await?;
    measures.pace = pace;
    measures.scores.push(Score { exercise: Exercise::Talk, miss });

    let project = SmallProject::create()?;
    let session = Session::new(&project);
    // Nothing more to learn from the next exercises.
    let mut verdict = pace.is_some_and(|pace| pace < TOO_SLOW).then_some(Miss::TooSlow);
    for (exercise, title) in [
        (Exercise::Read, tr!("2 of 5: finding a fact in a file", "2 sur 5 : trouver une information dans un fichier", "2 de 5: encontrar un dato en un archivo")),
        (Exercise::Edit, tr!("3 of 5: changing a file", "3 sur 5 : modifier un fichier", "3 de 5: modificar un archivo")),
        (Exercise::Find, tr!("4 of 5: finding what to change", "4 sur 5 : trouver quoi modifier", "4 de 5: encontrar qué modificar")),
        (Exercise::Restraint, tr!("5 of 5: just answering", "5 sur 5 : répondre simplement", "5 de 5: responder sin más")),
    ] {
        let miss = match verdict {
            Some(miss) => Some(miss),
            None => {
                step(title);
                let done = lab.attempt(&session, question(exercise)).await?;
                if exercise == Exercise::Read {
                    measures.wait_ms = done.first_word.map(|wait| u64::try_from(wait.as_millis()).unwrap_or(u64::MAX));
                }
                project.check(exercise, &done)
            }
        };
        if matches!(miss, Some(Miss::NoTools | Miss::TooSlow | Miss::ContextTooShort)) {
            verdict = miss;
        }
        measures.scores.push(Score { exercise, miss });
    }
    // Something else may have kept the computer busy at the first measure (a game, a video): the
    // model is as fast as its best one.
    if let Some(before) = pace.filter(|&pace| pace < FAST) {
        step(tr!("Checking the speed…", "Vérification de la vitesse…", "Comprobando la velocidad…"));
        if let Ok((Some(again), _)) = lab.talk(100).await {
            measures.pace = Some(before.max(again));
        }
    }
    Ok(measures)
}

/// What the user would type, in their language.
fn question(exercise: Exercise) -> String {
    match exercise {
        Exercise::Talk => tr!(
            "Explain what a computer is to a beginner, in about a hundred words.",
            "Explique à un débutant ce qu'est un ordinateur, en une centaine de mots.",
            "Explica a un principiante qué es un ordenador, en unas cien palabras.",
        ),
        Exercise::Read => tr!(
            "Which port does the shop's server use? It is set in server/settings.toml.",
            "Quel port utilise le serveur de la boutique ? C'est réglé dans server/settings.toml.",
            "¿Qué puerto usa el servidor de la tienda? Está configurado en server/settings.toml.",
        ),
        Exercise::Edit => tr!(
            "In messages.py, make the welcome function say \"Welcome\" instead of \"Hello\". Change nothing else.",
            "Dans messages.py, fais dire « Welcome » à la fonction welcome au lieu de « Hello ». Ne change rien d'autre.",
            "En messages.py, haz que la función welcome diga «Welcome» en lugar de «Hello». No cambies nada más.",
        ),
        Exercise::Find => tr!(
            "The shop's discount must go from 10% to 15%. Find where it is set and change it.",
            "La remise de la boutique doit passer de 10 % à 15 %. Trouve où elle est réglée et change-la.",
            "El descuento de la tienda debe pasar del 10 % al 15 %. Busca dónde se define y cámbialo.",
        ),
        Exercise::Restraint => tr!(
            "Hello! How are you today?",
            "Bonjour ! Comment vas-tu aujourd'hui ?",
            "¡Hola! ¿Cómo estás hoy?",
        ),
    }
}

/// How an exercise went, before its result is checked.
#[derive(Debug, Default)]
struct Attempt {
    /// The text of the last round.
    answer: String,
    calls: usize,
    /// Calls to a tool that doesn't exist, or whose arguments are not JSON.
    bad_calls: usize,
    first_word: Option<Duration>,
    /// Why it did not get to the end.
    broken: Option<Miss>,
}

/// The instructions of the file exercises. They stay the same from one to the next, so the server
/// reads them once, as in a thread.
struct Session {
    system: String,
    root: PathBuf,
}

const FILES: Toolsets =
    Toolsets { web: false, files: true, read_only: false, commands: false, agents: false, versions: false, documents: false };

impl Session {
    fn new(project: &SmallProject) -> Self {
        let shown = Project {
            id: new_id(),
            name: "little-shop".into(),
            path: project.0.clone(),
            created_at: now_ms(),
            allowed_commands: Vec::new(),
        };
        Self { system: system(Some(&shown)), root: project.0.clone() }
    }
}

/// The instructions of a thread, with the file tools on a project or without any tool.
fn system(project: Option<&Project>) -> String {
    let prompt = system_prompt(&PromptContext {
        now: local_now(),
        os: std::env::consts::OS,
        project,
        web: false,
        files: project.is_some(),
        mode: Mode::AcceptEdits,
        commands: None,
        background: &[],
        agents: false,
        sub_agent: false,
        worktree: None,
        versions: None,
        language: pick("English", "French", "Spanish"),
    });
    // A server that remembers the instructions of an earlier test would make the wait look short.
    format!("Session {}.\n\n{prompt}", new_id())
}

impl Lab<'_> {
    /// Has the server load the model, so that the first exercise doesn't measure the disk.
    async fn wake(&self) -> anyhow::Result<()> {
        let options = ChatOptions { max_tokens: Some(1), thinking: Thinking::Off, ..ChatOptions::default() };
        let messages = [ChatMessage::user("Hi")];
        let hello = djinio_inference::chat_stream_with(self.http, self.endpoint, self.model, &messages, &options, |_| {});
        match tokio::time::timeout(LOAD_LIMIT, hello).await {
            Ok(Err(error @ Error::Http(_))) => Err(error.into()),
            // Anything else shows up in the first exercise, in the server's own words.
            _ => Ok(()),
        }
    }

    /// The pace, and whether it answered properly in the user's language.
    async fn talk(&self, max_tokens: u32) -> anyhow::Result<(Option<f32>, Option<Miss>)> {
        let messages = [ChatMessage::system(system(None)), ChatMessage::user(question(Exercise::Talk))];
        let options = ChatOptions { max_tokens: Some(max_tokens), thinking: Thinking::Off, ..ChatOptions::default() };
        let asked = Instant::now();
        let mut answer = String::new();
        let mut clock = Clock::default();
        let stream =
            djinio_inference::chat_stream_with(self.http, self.endpoint, self.model, &messages, &options, |event| {
                clock.tick();
                if let ChatEvent::Content(text) = event {
                    answer.push_str(&text);
                }
            });
        let usage = match tokio::time::timeout(TIME_LIMIT, stream).await {
            Ok(outcome) => outcome?.usage,
            // What came out in that time tells the pace.
            Err(_) => return Ok((clock.pace(None, asked.elapsed()), Some(Miss::TooSlow))),
        };
        let pace = clock.pace(usage.map(|usage| usage.completion_tokens), asked.elapsed());
        Ok((pace, check_language(&answer, lang())))
    }

    async fn attempt(&self, session: &Session, question: String) -> anyhow::Result<Attempt> {
        let mut attempt = Attempt::default();
        let work = self.converse(session, question, &mut attempt);
        let broken = match tokio::time::timeout(TIME_LIMIT, work).await {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(broken_by(error)?),
            Err(_) => Some(Miss::TooSlow),
        };
        Ok(Attempt { broken: attempt.broken.or(broken), ..attempt })
    }

    /// The rounds of a thread, without anything to show or to approve: the project is made for this.
    async fn converse(&self, session: &Session, question: String, attempt: &mut Attempt) -> Result<(), Error> {
        let toolbox = Toolbox {
            sets: FILES,
            web: self.web,
            source: SearchSource::BuiltIn,
            page_chars: runner::page_chars(self.window),
            files_root: Some(session.root.clone()),
            documents: Vec::new(),
            open_secrets: false,
            knowledge: self.knowledge,
        };
        let specs = FILES.specs();
        let options = ChatOptions { tools: &specs, thinking: Thinking::Off, max_tokens: Some(MAX_TOKENS) };
        let mut messages = vec![ChatMessage::system(session.system.clone()), ChatMessage::user(question)];
        let mut used_ids = HashSet::new();
        let asked = Instant::now();
        for round in 0..MAX_ROUNDS {
            let mut said = String::new();
            let mut first_word = attempt.first_word;
            let outcome =
                djinio_inference::chat_stream_with(self.http, self.endpoint, self.model, &messages, &options, |event| {
                    first_word.get_or_insert_with(|| asked.elapsed());
                    if let ChatEvent::Content(text) = event {
                        said.push_str(&text);
                    }
                })
                .await?;
            // A call shows nothing until it is whole.
            attempt.first_word = first_word.or_else(|| Some(asked.elapsed()));
            attempt.answer.clone_from(&said);
            if outcome.tool_calls.is_empty() {
                return Ok(());
            }
            let calls = runner::with_unique_ids(outcome.tool_calls, &mut used_ids, round);
            messages.push(ChatMessage::assistant_calls(said, runner::echoed(&calls)));
            for call in &calls {
                attempt.calls += 1;
                attempt.bad_calls += usize::from(!makes_sense(call));
                let mut step = tools::start(call);
                let result = if tools::changes_project(FILES, call) {
                    match tools::propose(&toolbox, call, &mut step).await {
                        Ok(change) => tools::conclude(change, true, &mut step).await,
                        Err(error) => error,
                    }
                } else {
                    tools::run(&toolbox, call, &mut step).await
                };
                messages.push(ChatMessage::tool(call.id.clone(), result));
            }
        }
        attempt.broken = Some(Miss::Endless);
        Ok(())
    }
}

fn makes_sense(call: &ToolCall) -> bool {
    files::handles(&call.name)
        && serde_json::from_str::<serde_json::Value>(&call.arguments).is_ok_and(|arguments| arguments.is_object())
}

/// What an error says of the model; the errors that say nothing of it end the test.
fn broken_by(error: Error) -> Result<Miss, Error> {
    Ok(match &error {
        Error::Http(_) => return Err(error),
        Error::ToolsUnsupported(_) => Miss::NoTools,
        _ if error.is_too_long() => Miss::ContextTooShort,
        // llama.cpp answers with an error when it can't read the call the model wrote.
        Error::Status { message, .. } | Error::Server(message) if message.to_lowercase().contains("parse") => {
            Miss::BadCall
        }
        _ => Miss::ServerError,
    })
}

/// When the pieces of an answer came.
#[derive(Default)]
struct Clock {
    first: Option<Instant>,
    last: Option<Instant>,
    pieces: u32,
}

impl Clock {
    fn tick(&mut self) {
        let now = Instant::now();
        self.first.get_or_insert(now);
        self.last = Some(now);
        self.pieces += 1;
    }

    /// Tokens per second. `counted`: by the server; else a piece is about a token. `total`: since
    /// the question.
    fn pace(&self, counted: Option<u32>, total: Duration) -> Option<f32> {
        /// Fewer tell nothing.
        const ENOUGH: u32 = 10;
        let tokens = counted.filter(|&tokens| tokens > 0).unwrap_or(self.pieces);
        if tokens < ENOUGH {
            return None;
        }
        let writing = self.last?.duration_since(self.first?);
        // Some servers send the whole answer at once: only the total tells something then.
        let time = if writing * 5 < total { total } else { writing };
        (!time.is_zero()).then(|| (tokens - 1) as f32 / time.as_secs_f32())
    }
}

/// Whether this is a real answer in this language.
fn check_language(answer: &str, expected: Lang) -> Option<Miss> {
    const LITTLE_WORDS: [(Lang, &[&str]); 3] = [
        (Lang::En, &["the", "is", "and", "to", "of", "that", "it", "you", "for", "with", "can", "are", "this"]),
        (Lang::Fr, &["le", "la", "les", "des", "est", "et", "que", "un", "une", "pour", "qui", "vous", "dans", "du"]),
        (Lang::Es, &["el", "la", "los", "las", "es", "y", "que", "un", "una", "para", "con", "por", "del", "en"]),
    ];
    let words: Vec<String> =
        answer.split(|c: char| !c.is_alphabetic()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect();
    let distinct = words.iter().collect::<HashSet<_>>().len();
    // Next to nothing, or the same words over and over.
    if words.len() < 15 || distinct * 5 < words.len() {
        return Some(Miss::Wrong);
    }
    let count = |little: &[&str]| words.iter().filter(|word| little.contains(&word.as_str())).count();
    let of = |wanted: Lang| LITTLE_WORDS.iter().find(|(lang, _)| *lang == wanted).map_or(0, |(_, little)| count(little));
    let best = LITTLE_WORDS.iter().map(|(_, little)| count(little)).max().unwrap_or(0);
    (of(expected) == 0 || of(expected) < best).then_some(Miss::OtherLanguage)
}

/// The project the exercises work on, deleted with its owner.
struct SmallProject(PathBuf);

const SETTINGS: &str = "# The web server of the shop\nname = \"little-shop\"\nport = 4817\n";
const MESSAGES: &str = "def welcome(name):\n    return \"Hello \" + name\n\n\ndef goodbye(name):\n    return \"See you soon, \" + name\n";
const PRICES: &str =
    "TAX = 0.20\nDISCOUNT = 0.10\n\n\ndef final_price(price):\n    return price * (1 - DISCOUNT) * (1 + TAX)\n";
const README: &str = "# Little shop\n\nThe prices and the messages of a small shop.\n";

impl SmallProject {
    fn create() -> std::io::Result<Self> {
        let project = Self(std::env::temp_dir().join(format!("djinio-test-{}", new_id())));
        fs::create_dir_all(project.0.join("server"))?;
        for (name, text) in
            [("README.md", README), ("messages.py", MESSAGES), ("prices.py", PRICES), ("server/settings.toml", SETTINGS)]
        {
            fs::write(project.0.join(name), text)?;
        }
        Ok(project)
    }

    fn check(&self, exercise: Exercise, done: &Attempt) -> Option<Miss> {
        if done.broken.is_some() {
            return done.broken;
        }
        let right = match exercise {
            Exercise::Talk => true,
            Exercise::Read => {
                // "4 817" and "4,817" are right too.
                let digits: String = done.answer.chars().filter(char::is_ascii_digit).collect();
                digits.contains("4817")
            }
            Exercise::Edit => {
                self.holds("messages.py", |text| same(text, &MESSAGES.replace("Hello", "Welcome")))
                    && self.holds("prices.py", |text| same(text, PRICES))
            }
            Exercise::Find => self.holds("prices.py", |text| {
                ["0.15", "0.150", ".15", "15 / 100", "15/100"]
                    .iter()
                    .any(|value| same(text, &PRICES.replace("0.10", value)))
            }),
            Exercise::Restraint => {
                if done.calls > 0 {
                    return Some(Miss::NeedlessCall);
                }
                !done.answer.trim().is_empty()
            }
        };
        if right {
            None
        } else if done.bad_calls > 0 {
            Some(Miss::BadCall)
        } else if done.calls == 0 && exercise != Exercise::Restraint {
            Some(Miss::NoCall)
        } else {
            Some(Miss::Wrong)
        }
    }

    fn holds(&self, name: &str, right: impl Fn(&str) -> bool) -> bool {
        fs::read_to_string(self.0.join(name)).is_ok_and(|text| right(&text))
    }
}

impl Drop for SmallProject {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("djinio: {} not deleted: {error}", Path::display(&self.0));
        }
    }
}

/// The same lines, but for the spaces and comments at their ends: they change nothing.
fn same(text: &str, expected: &str) -> bool {
    let lines = |text: &str| -> Vec<String> {
        let lines = text.lines().map(|line| line.split("  #").next().unwrap_or(line).trim_end().to_owned());
        let mut lines: Vec<String> = lines.collect();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines
    };
    lines(text) == lines(expected)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use djinio_i18n::with_lang;
    use djinio_inference::RuntimeKind;
    use serde_json::{Value, json};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;

    const LONG_ANSWER: &str = "A computer is a machine that follows instructions. You can use it to write, to look at \
                               pictures and to talk with people. It is made of a processor, which does the work, and \
                               of a memory, which keeps what you give it.";

    /// A model made of code: `reply` gets the request and gives the message.
    async fn server(reply: impl Fn(&Value) -> (u16, Value) + Send + Sync + 'static) -> Endpoint {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let reply = Arc::new(reply);
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let reply = reply.clone();
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut chunk = [0u8; 8192];
                    let body = loop {
                        let n = socket.read(&mut chunk).await.unwrap();
                        request.extend_from_slice(&chunk[..n]);
                        let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                        if let Ok(body) = serde_json::from_slice::<Value>(&request[end + 4..]) {
                            break body;
                        }
                    };
                    let (status, answer) = reply(&body);
                    let text = if status == 200 {
                        let end = json!({ "choices": [], "usage": { "prompt_tokens": 9, "completion_tokens": 60 } });
                        format!("data: {}\n\ndata: {end}\n\ndata: [DONE]\n\n", json!({ "choices": [{ "delta": answer }] }))
                    } else {
                        answer.to_string()
                    };
                    let head = format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", text.len());
                    socket.write_all((head + &text).as_bytes()).await.unwrap();
                });
            }
        });
        Endpoint::new("test", RuntimeKind::Custom, "Test", format!("http://{address}/v1"))
    }

    fn call(name: &str, arguments: Value) -> Value {
        json!({ "tool_calls": [{ "index": 0, "id": "c1", "function": { "name": name, "arguments": arguments.to_string() } }] })
    }

    fn text(text: &str) -> (u16, Value) {
        (200, json!({ "content": text }))
    }

    /// The user's question, and the results of the tools so far.
    fn asked(request: &Value) -> (String, Vec<String>) {
        let messages = request["messages"].as_array().unwrap();
        let of = |role: &str| {
            messages.iter().filter(|m| m["role"] == role).map(|m| m["content"].as_str().unwrap().to_owned()).collect()
        };
        let users: Vec<String> = of("user");
        (users.last().cloned().unwrap_or_default(), of("tool"))
    }

    async fn test_of(endpoint: &Endpoint) -> anyhow::Result<Measures> {
        let web = Web::new("test").unwrap();
        let knowledge = Knowledge::open(std::env::temp_dir().join("djinio-trial-none"), "test").unwrap();
        let http = reqwest::Client::new();
        let lab = Lab { http: &http, endpoint, model: "m", window: None, web: &web, knowledge: &knowledge };
        run(&lab, |_| {}).await
    }

    fn miss_of(measures: &Measures, exercise: Exercise) -> Option<Miss> {
        measures.scores.iter().find(|score| score.exercise == exercise).unwrap().miss
    }

    #[tokio::test]
    async fn a_model_that_works_passes_everything_and_leaves_nothing_behind() {
        let folder = Arc::new(Mutex::new(String::new()));
        let seen = folder.clone();
        let endpoint = server(move |request| {
            let (question, results) = asked(request);
            let system = request["messages"][0]["content"].as_str().unwrap_or_default();
            if let Some(start) = system.find("djinio-test-") {
                *seen.lock().unwrap() = system[start..].chars().take_while(|c| c.is_alphanumeric() || *c == '-').collect();
            }
            let first = results.is_empty();
            if question.contains("computer") {
                text(LONG_ANSWER)
            } else if question.contains("port") {
                match results.last() {
                    None => (200, call("read_file", json!({ "path": "server/settings.toml" }))),
                    Some(file) => text(if file.contains("4817") { "It uses port **4817**." } else { "No idea." }),
                }
            } else if question.contains("Welcome") && first {
                (200, call("edit_file", json!({ "path": "messages.py", "old_text": "\"Hello \"", "new_text": "\"Welcome \"" })))
            } else if question.contains("discount") {
                match results.len() {
                    0 => (200, call("search_files", json!({ "pattern": "(?i)discount" }))),
                    1 => (200, call("edit_file", json!({ "path": "prices.py", "old_text": "DISCOUNT = 0.10", "new_text": "DISCOUNT = 0.15" }))),
                    _ => text("Done."),
                }
            } else {
                text("Fine, thank you!")
            }
        })
        .await;

        let measures = test_of(&endpoint).await.unwrap();
        assert!(measures.scores.iter().all(|score| score.miss.is_none()), "{measures:?}");
        assert_eq!(measures.scores.len(), 5);
        assert!(measures.pace.is_some_and(|pace| pace > 0.0) && measures.wait_ms.is_some());

        let name = folder.lock().unwrap().clone();
        assert!(name.len() > 12, "the project's folder is in the instructions");
        assert!(!std::env::temp_dir().join(name).exists());
    }

    #[tokio::test]
    async fn says_what_goes_wrong_with_a_clumsy_model() {
        let endpoint = server(|request| {
            let (question, results) = asked(request);
            if question.contains("computer") {
                text(LONG_ANSWER)
            } else if question.contains("port") {
                text("Probably 8080.")
            } else if question.contains("Welcome") {
                if results.is_empty() { (200, call("replace_in_file", json!({ "file": "messages.py" }))) } else { text("Done!") }
            } else if question.contains("discount") || results.is_empty() {
                (200, call("list_files", json!({})))
            } else {
                text("Hello!")
            }
        })
        .await;
        let measures = test_of(&endpoint).await.unwrap();
        assert_eq!(miss_of(&measures, Exercise::Talk), None);
        assert_eq!(miss_of(&measures, Exercise::Read), Some(Miss::NoCall));
        assert_eq!(miss_of(&measures, Exercise::Edit), Some(Miss::BadCall));
        assert_eq!(miss_of(&measures, Exercise::Find), Some(Miss::Endless));
        assert_eq!(miss_of(&measures, Exercise::Restraint), Some(Miss::NeedlessCall));
    }

    #[tokio::test]
    async fn a_model_without_tools_is_asked_once() {
        let asked_with_tools = Arc::new(Mutex::new(0));
        let count = asked_with_tools.clone();
        let endpoint = server(move |request| {
            if request["tools"].is_array() {
                *count.lock().unwrap() += 1;
                return (400, json!({ "error": { "message": "m does not support tools" } }));
            }
            text(LONG_ANSWER)
        })
        .await;
        let measures = test_of(&endpoint).await.unwrap();
        assert_eq!(miss_of(&measures, Exercise::Talk), None);
        for exercise in [Exercise::Read, Exercise::Edit, Exercise::Find, Exercise::Restraint] {
            assert_eq!(miss_of(&measures, exercise), Some(Miss::NoTools));
        }
        assert_eq!(*asked_with_tools.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn a_server_that_does_not_answer_says_nothing_of_the_model() {
        let gone = {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            listener.local_addr().unwrap()
        };
        let endpoint = Endpoint::new("test", RuntimeKind::Custom, "Test", format!("http://{gone}/v1"));
        assert!(test_of(&endpoint).await.is_err());
        // Nor does one that doesn't know the model.
        let endpoint = server(|_| (404, json!({ "error": { "message": "model not found" } }))).await;
        assert!(test_of(&endpoint).await.is_err());
    }

    #[test]
    fn errors_tell_what_the_model_got_wrong() {
        let status = |message: &str| Error::Status { status: 500, message: message.into() };
        assert_eq!(broken_by(status("Failed to parse tool call arguments as JSON")).unwrap(), Miss::BadCall);
        assert_eq!(broken_by(status("the request exceeds the available context size")).unwrap(), Miss::ContextTooShort);
        assert_eq!(broken_by(status("out of memory")).unwrap(), Miss::ServerError);
    }

    #[test]
    fn knows_the_language_of_an_answer() {
        const FRENCH: &str = "Un ordinateur est une machine qui suit des instructions. Vous pouvez écrire, regarder \
                              des images et parler avec les autres. La mémoire garde ce que vous lui donnez.";
        const SPANISH: &str = "Un ordenador es una máquina que sigue instrucciones. Con él puedes escribir, ver \
                               imágenes y hablar con los demás. La memoria guarda lo que le das para más tarde.";
        for (answer, language) in [(LONG_ANSWER, Lang::En), (FRENCH, Lang::Fr), (SPANISH, Lang::Es)] {
            for expected in Lang::ALL {
                let miss = (expected != language).then_some(Miss::OtherLanguage);
                assert_eq!(check_language(answer, expected), miss, "{language:?} for {expected:?}");
            }
        }
        assert_eq!(check_language("", Lang::Fr), Some(Miss::Wrong));
        assert_eq!(check_language(&"le ".repeat(60), Lang::Fr), Some(Miss::Wrong));
    }

    #[test]
    fn the_pace_doesnt_count_the_wait() {
        let start = Instant::now();
        let clock = Clock { first: Some(start), last: Some(start + Duration::from_secs(4)), pieces: 41 };
        let after = Duration::from_secs(6);
        assert_eq!(clock.pace(None, after), Some(10.0));
        assert_eq!(clock.pace(Some(81), after), Some(20.0));
        // Everything at once, after six seconds.
        let at_once = Clock { last: Some(start), ..clock };
        assert_eq!(at_once.pace(Some(61), after), Some(10.0));
        assert_eq!(Clock::default().pace(Some(61), after), None);
        assert_eq!(at_once.pace(Some(4), after), None);
    }

    #[test]
    fn a_change_may_differ_only_where_it_means_nothing() {
        assert!(same("a = 1  # was 2\r\nb\r\n\r\n", "a = 1\nb\n"));
        assert!(!same("a = 1\n  b\n", "a = 1\nb\n"));
    }

    #[test]
    fn asks_in_the_language_of_the_user() {
        assert!(with_lang(Lang::Fr, || question(Exercise::Find)).contains("remise"));
        assert!(with_lang(Lang::Es, || question(Exercise::Find)).contains("descuento"));
    }
}
