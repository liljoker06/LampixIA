//! One dictation, from the first word to the last: the sound comes in, the words go out.

use std::{
    pin::{Pin, pin},
    time::{Duration, Instant},
};

use djinio_voice::{Job, Listener, Microphone, Sound};
use serde::Serialize;
use tokio::{
    sync::mpsc::UnboundedReceiver,
    time::{MissedTickBehavior, interval},
};

/// How often the interface hears about the voice.
const PULSE: Duration = Duration::from_millis(70);
/// A microphone left open for nothing closes by itself.
const FORGOTTEN: Duration = Duration::from_secs(120);

/// What the user asks of the dictation under way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Nothing more to say: write what is left.
    Finish,
    /// Forget it all.
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// It listens already, but the engine is still starting: the words will come later.
    Preparing,
    Listening,
    /// The microphone is closed, the last words are being written.
    Finishing,
}

/// What the interface is told.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Said {
    /// Several times a second. `deaf`: the microphone gives nothing at all.
    Pulse { stage: Stage, level: f32, deaf: bool },
    /// The whole text so far: what stays, and what may still change.
    Text { settled: String, live: String },
    /// The last thing said, with the text to keep.
    Over { text: String, error: Option<String> },
}

/// What a dictation listens to.
pub struct Ears {
    /// Closed when it goes. `None` in the tests.
    pub microphone: Option<Microphone>,
    pub sounds: UnboundedReceiver<Sound>,
    pub orders: UnboundedReceiver<Order>,
}

type Writing = Pin<Box<dyn Future<Output = (anyhow::Result<String>, Duration)> + Send>>;

/// Follows a dictation to its end. `before`: the text it follows. `engine` gives what writes a job
/// down, once it is ready: the voice is heard, and kept, in the meantime.
pub async fn follow<W, A>(
    mut ears: Ears,
    before: &str,
    engine: impl Future<Output = anyhow::Result<W>> + Send,
    tell: impl Fn(Said) + Send,
) where
    W: Fn(Job) -> A + Send,
    A: Future<Output = anyhow::Result<String>> + Send + 'static,
{
    let mut listener = Listener::new(before);
    let mut engine = pin!(engine);
    let mut write: Option<W> = None;
    let mut writing: Option<Writing> = None;
    let mut open = true;
    let mut problem: Option<String> = None;
    let mut pulse = interval(PULSE);
    pulse.set_missed_tick_behavior(MissedTickBehavior::Skip);

    loop {
        if listener.take_outdated() {
            writing = None;
        }
        if let Some(write) = write.as_ref().filter(|_| writing.is_none())
            && let Some(job) = listener.next_job()
        {
            let (started, answer) = (Instant::now(), write(job));
            writing = Some(Box::pin(async move { (answer.await, started.elapsed()) }));
        }
        // Someone who said nothing doesn't wait for the engine.
        if listener.is_done() {
            break;
        }
        tokio::select! {
            sound = ears.sounds.recv(), if open => {
                match sound {
                    Some(Sound::Heard(samples)) => listener.hear(&samples),
                    // What was said until then is kept.
                    Some(Sound::Lost(error)) => {
                        problem = Some(error.to_string());
                        open = false;
                    }
                    None => open = false,
                }
                open &= listener.quiet_for() < FORGOTTEN;
                if !open {
                    ears.microphone = None;
                    listener.finish();
                }
            }
            ready = &mut engine, if write.is_none() => match ready {
                Ok(ready) => write = Some(ready),
                Err(error) => {
                    problem = Some(format!("{error:#}"));
                    break;
                }
            },
            (answer, took) = async { writing.as_mut().expect("only asked when there is one").await },
                if writing.is_some() =>
            {
                writing = None;
                match answer {
                    Ok(text) => {
                        listener.written(&text, took);
                        tell(Said::Text { settled: listener.settled().into(), live: listener.live().into() });
                    }
                    Err(error) => {
                        problem = Some(format!("{error:#}"));
                        break;
                    }
                }
            }
            order = ears.orders.recv() => match order {
                Some(Order::Finish) => {
                    open = false;
                    ears.microphone = None;
                    listener.finish();
                }
                Some(Order::Cancel) | None => break,
            },
            _ = pulse.tick() => {
                let stage = match (open, write.is_some()) {
                    (false, _) => Stage::Finishing,
                    (true, false) => Stage::Preparing,
                    (true, true) => Stage::Listening,
                };
                tell(Said::Pulse { stage, level: listener.level(), deaf: listener.is_deaf() });
            }
        }
    }
    // Whatever stopped it, the words the user has seen are theirs.
    let text = [listener.settled(), listener.live()].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>();
    tell(Said::Over { text: text.join(" "), error: problem });
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

    use super::*;

    const RATE: usize = djinio_voice::RATE;

    /// `milliseconds` of a voice, or of the quiet of a room.
    fn sound(milliseconds: usize, voice: bool) -> Sound {
        let loud = if voice { 0.2 } else { 0.0005 };
        let samples = (0..RATE * milliseconds / 1000).map(|i| loud * (i as f32 * 0.3).sin() * (i as f32 * 0.7).cos());
        Sound::Heard(samples.collect())
    }

    type Told = Arc<Mutex<Vec<Said>>>;

    /// A dictation whose engine answers "one", then "two"… for each settled piece of sound.
    fn dictation() -> (UnboundedSender<Sound>, UnboundedSender<Order>, Told, tauri::async_runtime::JoinHandle<()>) {
        let (sounds, heard) = unbounded_channel();
        let (orders, ordered) = unbounded_channel();
        let ears = Ears { microphone: None, sounds: heard, orders: ordered };
        let told = Told::default();
        let tell = {
            let told = told.clone();
            move |said| told.lock().unwrap().push(said)
        };
        let engine = async {
            Ok(|job: Job| async move {
                let count = job.after.split_whitespace().count();
                Ok(["One.", "Two.", "Three."][count].to_owned())
            })
        };
        let follow = tauri::async_runtime::spawn(follow(ears, "", engine, tell));
        (sounds, orders, told, follow)
    }

    fn end(told: &Told) -> (String, Option<String>) {
        match told.lock().unwrap().last() {
            Some(Said::Over { text, error }) => (text.clone(), error.clone()),
            other => panic!("not over: {other:?}"),
        }
    }

    #[tokio::test]
    async fn the_words_come_as_they_are_spoken() {
        let (sounds, orders, told, follow) = dictation();
        for part in [sound(300, false), sound(1500, true), sound(1500, false), sound(1500, true)] {
            sounds.send(part).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        orders.send(Order::Finish).unwrap();
        follow.await.unwrap();
        assert_eq!(end(&told), ("One. Two.".into(), None));
        let told = told.lock().unwrap();
        assert!(told.contains(&Said::Text { settled: "One.".into(), live: "Two.".into() }), "{told:?}");
        assert!(told.iter().any(|said| matches!(said, Said::Pulse { stage: Stage::Listening, .. })));
    }

    #[tokio::test]
    async fn a_microphone_unplugged_leaves_the_words() {
        let (sounds, _orders, told, follow) = dictation();
        for part in [sound(300, false), sound(1500, true)] {
            sounds.send(part).unwrap();
        }
        sounds.send(Sound::Lost(djinio_voice::Error::Missing)).unwrap();
        follow.await.unwrap();
        assert_eq!(end(&told), ("One.".into(), Some(djinio_voice::Error::Missing.to_string())));
    }

    #[tokio::test]
    async fn a_silent_or_forgotten_dictation_ends() {
        let (sounds, orders, told, follow) = dictation();
        sounds.send(sound(800, false)).unwrap();
        orders.send(Order::Finish).unwrap();
        follow.await.unwrap();
        assert_eq!(end(&told), (String::new(), None));

        let (sounds, _orders, told, follow) = dictation();
        for _ in 0..13 {
            let _ = sounds.send(sound(10_000, false));
        }
        follow.await.unwrap();
        assert_eq!(end(&told), (String::new(), None));
    }

    #[tokio::test]
    async fn an_engine_that_fails_says_why() {
        let (sounds, heard) = unbounded_channel();
        let (_orders, ordered) = unbounded_channel();
        let told = Told::default();
        let tell = {
            let told = told.clone();
            move |said| told.lock().unwrap().push(said)
        };
        sounds.send(sound(500, true)).unwrap();
        let engine = async { Err::<fn(Job) -> std::future::Ready<anyhow::Result<String>>, _>(anyhow::anyhow!("no luck")) };
        follow(Ears { microphone: None, sounds: heard, orders: ordered }, "", engine, tell).await;
        assert_eq!(end(&told), (String::new(), Some("no luck".into())));
    }
}
