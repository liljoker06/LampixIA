//! What to write down, and when. The words since the last pause are written again and again
//! while they are spoken, so that the text follows the voice: whatever comes after may change
//! how they are understood. A pause settles them, and the next ones start afresh.
//!
//! Nothing here waits or runs: the sound comes in, the jobs come out one at a time, and time
//! itself is counted in samples.

use std::{collections::VecDeque, time::Duration};

use crate::RATE;

/// What the loudness is measured on: 30 ms.
const FRAME: usize = RATE * 30 / 1000;
/// Sound kept before the first word and after the last one.
const LEAD: usize = frames(250);
const TRAIL: usize = frames(300);
/// Loud frames, out of the last few, that make a voice and not a click.
const ONSET: (usize, usize) = (4, 8);
/// A pause this long settles what was said.
const PAUSE: usize = frames(1200);
/// So does a shorter one, once there is enough to understand it well.
const SHORT_PAUSE: usize = frames(400);
const ENOUGH: usize = frames(15_000);
/// No more than this at a time: Whisper hears 30 seconds at once.
const LONGEST: usize = frames(28_000);
/// Where to look for the quietest place to cut someone who never pauses.
const CUT_WITHIN: usize = frames(10_000);
/// The words are worth writing at once when the voice rests this long…
const REST: usize = frames(350);
/// … and otherwise when there is this much more to hear.
const MORE: usize = frames(500);
/// How far back the background noise is looked for.
const NOISE_MEMORY: usize = frames(4_000);
/// A microphone that gives nothing above this, for this long, isn't hearing anyone.
const DEAF: f32 = -65.0;
const DEAF_FOR: usize = frames(5_000);

const fn frames(milliseconds: usize) -> usize {
    milliseconds * RATE / 1000 / FRAME
}

/// Something to write down.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub audio: Vec<f32>,
    /// What was settled just before, for the words to follow on.
    pub after: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    /// Its answer stays.
    Settle,
    /// A look at the words so far, up to this frame.
    Glance { end: usize },
}

#[derive(Default)]
pub struct Listener {
    /// Less than a frame, not measured yet.
    rest: Vec<f32>,
    /// The sound since the last pause, and the loudness of each of its frames, in decibels.
    clip: Vec<f32>,
    levels: Vec<f32>,
    /// The first frame of the voice in the clip, and the one after its last.
    voice: Option<(usize, usize)>,
    /// The loudness of the last frames, whatever became of them.
    noise: VecDeque<f32>,
    /// Settled sound that waits to be written.
    waiting: VecDeque<Vec<f32>>,
    at_work: Option<Work>,
    /// How far in the clip `live` goes.
    seen: usize,
    outdated: bool,
    /// Frames heard since the beginning, and before which to leave the machine alone.
    heard: usize,
    not_before: usize,
    /// When the last word was heard.
    last_word: usize,
    loudest: f32,
    /// The last character of the text all this follows.
    follows: Option<char>,
    settled: String,
    live: String,
    over: bool,
}

impl Listener {
    /// `before`: the text that the words will follow.
    pub fn new(before: &str) -> Self {
        let follows = before.trim_end_matches([' ', '\t']).chars().last();
        Self { loudest: f32::NEG_INFINITY, follows, ..Self::default() }
    }

    /// The text that stays.
    pub fn settled(&self) -> &str {
        &self.settled
    }

    /// What follows it for now, and may still change.
    pub fn live(&self) -> &str {
        &self.live
    }

    /// How loud it is now, between 0 and 1.
    pub fn level(&self) -> f32 {
        let last = self.noise.iter().rev().take(3).copied().fold(f32::NEG_INFINITY, f32::max);
        ((last + 60.0) / 45.0).clamp(0.0, 1.0)
    }

    /// The microphone gives nothing but silence since the beginning.
    pub fn is_deaf(&self) -> bool {
        self.heard >= DEAF_FOR && self.loudest < DEAF
    }

    /// How long nobody has spoken.
    pub fn quiet_for(&self) -> Duration {
        Duration::from_millis(((self.heard - self.last_word) * FRAME * 1000 / RATE) as u64)
    }

    pub fn hear(&mut self, samples: &[f32]) {
        if self.over {
            return;
        }
        self.rest.extend_from_slice(samples);
        let whole = self.rest.len() / FRAME * FRAME;
        let frames: Vec<f32> = self.rest.drain(..whole).collect();
        for frame in frames.as_chunks::<FRAME>().0 {
            self.hear_frame(frame);
        }
    }

    fn hear_frame(&mut self, frame: &[f32]) {
        let level = decibels(frame);
        self.heard += 1;
        self.loudest = self.loudest.max(level);
        self.noise.push_back(level);
        if self.noise.len() > NOISE_MEMORY {
            self.noise.pop_front();
        }
        self.clip.extend_from_slice(frame);
        self.levels.push(level);
        let threshold = self.threshold();
        let count = self.levels.len();
        match &mut self.voice {
            Some((_, end)) => {
                // Two in a row: a click makes no word last.
                if level > threshold && self.levels[count.saturating_sub(2)] > threshold {
                    *end = count;
                    self.last_word = self.heard;
                }
            }
            None => {
                let recent = count.saturating_sub(ONSET.1);
                let mut loud = (recent..count).filter(|&i| self.levels[i] > threshold);
                let first = loud.next();
                if let Some(first) = first.filter(|_| loud.count() + 1 >= ONSET.0) {
                    self.voice = Some((first, count));
                    self.last_word = self.heard;
                } else {
                    self.drop_frames(count.saturating_sub(LEAD + ONSET.1));
                }
            }
        }
        self.settle_at_a_pause();
    }

    /// What tells a voice from the background: well above the quietest of the last seconds.
    fn threshold(&self) -> f32 {
        let mut levels: Vec<f32> = self.noise.iter().copied().collect();
        let place = levels.len() * 15 / 100;
        let (_, quiet, _) = levels.select_nth_unstable_by(place, f32::total_cmp);
        (*quiet + 9.0).clamp(-55.0, -26.0)
    }

    fn settle_at_a_pause(&mut self) {
        let Some((begin, end)) = self.voice else { return };
        let (count, spoken) = (self.levels.len(), end - begin);
        let silence = count - end;
        if silence >= PAUSE || (silence >= SHORT_PAUSE && spoken >= ENOUGH) {
            self.settle();
        } else if count - begin >= LONGEST {
            self.cut();
        }
    }

    /// The words of the clip are over.
    fn settle(&mut self) {
        let Some((_, end)) = self.voice else { return };
        match self.at_work {
            // What is being written has them all: its answer will do.
            Some(Work::Glance { end: seen }) if seen == end => self.at_work = Some(Work::Settle),
            None if self.seen == end => self.keep_live(),
            _ => {
                self.outdate();
                let words = self.words();
                self.waiting.push_back(words);
            }
        }
        self.voice = None;
        self.seen = 0;
        self.drop_frames(self.levels.len().saturating_sub(LEAD));
    }

    /// Someone who never pauses: cut where they are the quietest.
    fn cut(&mut self) {
        let Some((begin, end)) = self.voice else { return };
        let count = self.levels.len();
        let around = |i: usize| self.levels[i - 2..=i + 2].iter().sum::<f32>();
        let place = (count - CUT_WITHIN..count - REST)
            .min_by(|&a, &b| around(a).total_cmp(&around(b)))
            .expect("the clip is longer than that");
        self.outdate();
        let from = begin.saturating_sub(LEAD);
        self.waiting.push_back(self.clip[from * FRAME..place * FRAME].to_vec());
        self.drop_frames(place);
        self.voice = Some((0, end.saturating_sub(place).max(1)));
        self.seen = 0;
    }

    fn outdate(&mut self) {
        if matches!(self.at_work, Some(Work::Glance { .. })) {
            self.at_work = None;
            self.outdated = true;
        }
    }

    /// Whether the job under way is no longer worth finishing. Says so once.
    pub fn take_outdated(&mut self) -> bool {
        std::mem::take(&mut self.outdated)
    }

    /// The voice in the clip, with a little of the silence around it.
    fn words(&self) -> Vec<f32> {
        let Some((begin, end)) = self.voice else { return Vec::new() };
        let last = (end + TRAIL).min(self.levels.len());
        self.clip[begin.saturating_sub(LEAD) * FRAME..last * FRAME].to_vec()
    }

    fn drop_frames(&mut self, count: usize) {
        self.levels.drain(..count);
        self.clip.drain(..count * FRAME);
    }

    /// The next thing to write, unless something is being written already.
    pub fn next_job(&mut self) -> Option<Job> {
        if self.at_work.is_some() {
            return None;
        }
        if let Some(mut audio) = self.waiting.pop_front() {
            // A machine that is late catches up: a long clip takes hardly longer than a short one.
            while let Some(next) = self.waiting.front()
                && audio.len() + next.len() <= LONGEST * FRAME
            {
                audio.extend(self.waiting.pop_front().expect("just seen"));
            }
            self.at_work = Some(Work::Settle);
            return Some(self.job(audio));
        }
        let (_, end) = self.voice?;
        let count = self.levels.len();
        let rests = count - end >= REST;
        let due = self.heard >= self.not_before && end >= self.seen + MORE;
        if end == self.seen || !(rests || due) {
            return None;
        }
        self.at_work = Some(Work::Glance { end });
        Some(self.job(self.words()))
    }

    fn job(&self, audio: Vec<f32>) -> Job {
        Job { audio, after: self.settled.clone() }
    }

    /// The answer to the last job, and the time it took.
    pub fn written(&mut self, text: &str, took: Duration) {
        // As long to rest as to work: it isn't alone on this machine.
        self.not_before = self.heard + took.as_millis() as usize * RATE / 1000 / FRAME;
        match self.at_work.take() {
            Some(Work::Glance { end }) => {
                self.live = self.dressed(text);
                self.seen = end;
            }
            Some(Work::Settle) => {
                self.live = self.dressed(text);
                self.keep_live();
            }
            None => {}
        }
    }

    /// The words as they will read, with a capital where a sentence starts: Whisper forgets some.
    fn dressed(&self, text: &str) -> String {
        let words = tidy(text);
        let last = self.settled.chars().last().or(self.follows);
        let mut letters = words.chars();
        match letters.next() {
            Some(first) if last.is_none_or(|c| "\n.!?…。！？".contains(c)) => first.to_uppercase().chain(letters).collect(),
            _ => words,
        }
    }

    fn keep_live(&mut self) {
        let live = std::mem::take(&mut self.live);
        if !self.settled.is_empty() && !live.is_empty() {
            self.settled.push(' ');
        }
        self.settled.push_str(&live);
    }

    /// Nothing more will be heard: what was said last is over too.
    pub fn finish(&mut self) {
        if !self.over {
            self.settle();
            self.over = true;
        }
    }

    /// Everything is written.
    pub fn is_done(&self) -> bool {
        self.over && self.at_work.is_none() && self.waiting.is_empty()
    }
}

fn decibels(frame: &[f32]) -> f32 {
    // Without what stays the same from one sample to the next: hums and cheap microphones.
    let (mut last, mut energy) = (frame[0], 0.0);
    let mut smooth = 0.0;
    for &sample in frame {
        smooth = 0.95 * (smooth + sample - last);
        last = sample;
        energy += smooth * smooth;
    }
    10.0 * (energy / frame.len() as f32).max(1e-12).log10()
}

/// What Whisper learned from subtitles, and writes over silence.
const CREDITS: [&str; 9] = [
    "amara.org",
    "sous-titrage st'",
    "sous-titrage société radio-canada",
    "sous-titres réalisés",
    "sous-titres par",
    "subtitles by",
    "subtitled by",
    "subtítulos realizados",
    "subtítulos por",
];

/// This much of the same thing again is no longer someone who insists.
const LOOP: usize = 40;

/// Whisper sometimes writes the same words over and over, until it runs out of room: once is
/// enough. It may stop in the middle of one.
fn without_loop(text: &str) -> &str {
    let letters: Vec<(usize, char)> = text.char_indices().collect();
    let count = letters.len();
    for period in 1..=count / 2 {
        let again = (period..count).rev().take_while(|&i| letters[i].1 == letters[i - period].1).count();
        if again >= period.max(LOOP) {
            return text[..letters[count - again].0].trim_end_matches([' ', ',']);
        }
    }
    text
}

/// The words alone: no line breaks (they may fall within a word), no "[music]", no credits.
fn tidy(text: &str) -> String {
    let mut words = String::with_capacity(text.len());
    let mut aside = false;
    for c in text.chars() {
        match c {
            '[' => aside = true,
            ']' => aside = false,
            '\n' | '\r' | '♪' | '♫' => {}
            _ if !aside => words.push(c),
            _ => {}
        }
    }
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let plain = words.to_lowercase().replace('’', "'");
    let sung = (words.starts_with('(') && words.ends_with(')')) || (words.starts_with('*') && words.ends_with('*'));
    if sung || !words.chars().any(char::is_alphanumeric) || CREDITS.iter().any(|credit| plain.contains(credit) && plain.len() < 120) {
        return String::new();
    }
    without_loop(&words).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: usize = RATE;

    /// Something like a voice: syllables, five a second.
    fn voice(seconds: f32) -> Vec<f32> {
        (0..(seconds * SECOND as f32) as usize)
            .map(|i| {
                let t = i as f32 / SECOND as f32;
                (t * 5.0 * std::f32::consts::PI).sin().abs() * 0.2 * (t * 1300.0).sin()
            })
            .collect()
    }

    /// A quiet room.
    fn room(seconds: f32) -> Vec<f32> {
        (0..(seconds * SECOND as f32) as usize).map(|i| 0.002 * ((i * 7919) as f32).sin()).collect()
    }

    fn seconds(job: &Job) -> f32 {
        job.audio.len() as f32 / SECOND as f32
    }

    /// Hears it as a microphone gives it, and answers each job at once with `answer`.
    fn play(listener: &mut Listener, sound: &[f32], answer: impl Fn(&Job) -> String) -> Vec<Job> {
        let mut jobs = Vec::new();
        for piece in sound.chunks(640) {
            listener.hear(piece);
            assert!(!listener.take_outdated(), "answered at once");
            while let Some(job) = listener.next_job() {
                listener.written(&answer(&job), Duration::from_millis(50));
                jobs.push(job);
            }
        }
        jobs
    }

    #[test]
    fn the_text_follows_the_voice_then_a_pause_settles_it() {
        let mut listener = Listener::new("");
        play(&mut listener, &room(1.0), |_| panic!("nothing was said"));
        let jobs = play(&mut listener, &voice(3.0), |job| format!(" {:.0} seconds", seconds(job)));
        assert!((4..=7).contains(&jobs.len()), "{} looks", jobs.len());
        assert!(seconds(&jobs[0]) < 1.2, "the first words come soon: {}", seconds(&jobs[0]));
        assert_eq!((listener.settled(), listener.live()), ("", "3 seconds"));

        // A last look at the whole, and no other once the pause settles it.
        let after = play(&mut listener, &room(2.0), |job| format!(" The {:.0} seconds.", seconds(job)));
        assert_eq!(after.len(), 1);
        assert!((3.2..3.7).contains(&seconds(&after[0])), "{}", seconds(&after[0]));
        assert_eq!((listener.settled(), listener.live()), ("The 4 seconds.", ""));

        let next = play(&mut listener, &voice(1.0), |_| " And more".into());
        assert_eq!(next[0].after, "The 4 seconds.");
        listener.finish();
        assert!(!listener.is_done(), "the very end was not looked at");
        let last = listener.next_job().unwrap();
        listener.written(" And more, done.", Duration::ZERO);
        assert!(seconds(&last) > 1.0 && listener.is_done());
        assert_eq!(listener.settled(), "The 4 seconds. And more, done.");
    }

    #[test]
    fn noise_clicks_and_silence_are_not_words() {
        let mut listener = Listener::new("");
        let loud: Vec<f32> = room(6.0).iter().map(|s| s * 12.0).collect();
        // A noisy place, from the start: known as such within a second or two.
        play(&mut listener, &loud, |_| " [Musique]\n".into());
        assert_eq!((listener.settled(), listener.live()), ("", ""));
        let mut listener = Listener::new("");
        let mut clicks = room(4.0);
        for at in [SECOND, 2 * SECOND, 3 * SECOND] {
            clicks[at..at + 300].fill(0.5);
        }
        play(&mut listener, &clicks, |_| panic!("only clicks"));
        assert!(!listener.is_deaf());
        listener.finish();
        assert!(listener.is_done() && listener.settled().is_empty());

        let mut listener = Listener::new("");
        play(&mut listener, &vec![0.0; 6 * SECOND], |_| panic!("silence"));
        assert!(listener.is_deaf());
        play(&mut listener, &voice(0.5), |_| String::new());
        assert!(!listener.is_deaf());
    }

    #[test]
    fn a_slow_machine_catches_up() {
        let mut listener = Listener::new("");
        listener.hear(&voice(1.0));
        assert!(listener.next_job().is_some());
        // Three sentences more while it works on the first look.
        listener.hear(&voice(1.0));
        for _ in 0..3 {
            listener.hear(&room(1.5));
            listener.hear(&voice(2.0));
        }
        assert!(listener.take_outdated() && !listener.take_outdated());
        let late = listener.next_job().unwrap();
        assert!((7.0..8.5).contains(&seconds(&late)), "the three first at once: {}", seconds(&late));
        assert!(listener.next_job().is_none(), "one at a time");
        listener.written("One two three.", Duration::from_secs(4));
        assert_eq!(listener.settled(), "One two three.");
        // Then it rests as long as it worked, unless the voice does.
        assert!(listener.next_job().is_none());
        listener.hear(&room(0.5));
        assert!(listener.next_job().is_some());
    }

    #[test]
    fn an_answer_under_way_settles_what_it_covers() {
        let mut listener = Listener::new("");
        listener.hear(&voice(2.0));
        listener.hear(&room(0.5));
        let job = listener.next_job().unwrap();
        listener.hear(&room(1.5));
        assert!(!listener.take_outdated() && listener.next_job().is_none());
        listener.written(" All of it.", Duration::from_secs(1));
        assert_eq!((listener.settled(), listener.live()), ("All of it.", ""));
        assert!(seconds(&job) > 2.0 && listener.next_job().is_none());
    }

    #[test]
    fn someone_who_never_pauses_is_cut_where_they_are_quietest() {
        let mut listener = Listener::new("");
        let mut speech = voice(40.0);
        let breath = 22 * SECOND..22 * SECOND + SECOND / 5;
        speech[breath.clone()].iter_mut().for_each(|s| *s *= 0.01);
        let jobs = play(&mut listener, &speech, |_| " words".into());
        let longest = jobs.iter().map(seconds).fold(0.0, f32::max);
        assert!(longest <= 28.5, "{longest}");
        assert!(jobs.iter().any(|job| (21.9..22.4).contains(&seconds(job))), "cut at the breath");
        listener.finish();
        while let Some(_job) = listener.next_job() {
            listener.written(" words", Duration::ZERO);
        }
        assert_eq!(listener.settled(), "Words words");
    }

    #[test]
    fn long_speech_settles_at_a_shorter_pause() {
        let mut listener = Listener::new("");
        play(&mut listener, &voice(5.0), |_| " a".into());
        play(&mut listener, &room(0.6), |_| " a".into());
        assert_eq!(listener.settled(), "", "too short a pause for a short clip");
        play(&mut listener, &voice(12.0), |_| " b".into());
        play(&mut listener, &room(0.6), |_| " b".into());
        assert_eq!(listener.settled(), "B");
    }

    #[test]
    fn only_the_words_are_kept() {
        assert_eq!(tidy(" Bonjour, je voud\nrais un café.\n"), "Bonjour, je voudrais un café.");
        assert_eq!(tidy(" one\n two\n"), "one two");
        for nothing in ["", " ...", " [BLANK_AUDIO]\n", "(rires)", "♪♪", " Sous-titres réalisés para la communauté d'Amara.org"] {
            assert_eq!(tidy(nothing), "", "{nothing}");
        }
        assert_eq!(tidy(" Un appel (urgent) [bruit] à passer"), "Un appel (urgent) à passer");
    }

    #[test]
    fn what_whisper_repeats_without_end_is_written_once() {
        let base = format!(" Utilise PostgreSQL pour la base{}", " de la base".repeat(40));
        assert_eq!(tidy(&base), "Utilise PostgreSQL pour la base de");
        assert_eq!(tidy(&format!(" En fichiers {}Exc", "Excel, ".repeat(30))), "En fichiers Excel");
        assert_eq!(tidy(&"最後に".repeat(30)), "最後に");
        let sentence = "je trouve que c'est devenu compliqué et que personne ne sait plus où se trouvent les choses";
        assert_eq!(tidy(&format!("{sentence} {sentence} je trouve")), sentence);
        for said in ["Non, non, non, non !", "Oui oui oui oui oui", "Ha ha ha ha ha ha ha"] {
            assert_eq!(tidy(said), said);
        }
    }

    #[test]
    fn a_sentence_starts_with_a_capital() {
        let written = |before: &str, text: &str| {
            let mut listener = Listener::new(before);
            listener.hear(&voice(1.0));
            listener.next_job().unwrap();
            listener.written(text, Duration::ZERO);
            listener.live().to_owned()
        };
        for before in ["", "Bonjour ! ", "Une liste :\n", "Oui."] {
            assert_eq!(written(before, " écris un test."), "Écris un test.", "{before:?}");
        }
        for before in ["Peux-tu ", "Alors,"] {
            assert_eq!(written(before, " écris un test ?"), "écris un test ?", "{before:?}");
        }
    }
}
