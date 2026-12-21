//! The microphone. The system's own thread fills it, another one keeps it open: a stream may
//! have to stay on the thread that made it.

use std::sync::mpsc as std_mpsc;

use cpal::{
    ErrorKind, SampleFormat,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use serde::Serialize;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::{Error, resample::Resampler};

/// What a microphone gives.
#[derive(Debug, Clone, PartialEq)]
pub enum Sound {
    /// Samples at [`crate::RATE`], between -1 and 1.
    Heard(Vec<f32>),
    /// It is gone (unplugged, taken back by the system): nothing more will come.
    Lost(Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicrophoneInfo {
    /// Stays the same from one start of the computer to the next.
    pub id: String,
    pub name: String,
    /// The one the system uses by default.
    pub is_default: bool,
}

/// The microphones plugged in. Blocking: up to a few tenths of a second.
pub fn microphones() -> Vec<MicrophoneInfo> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|device| device.id().ok());
    let Ok(devices) = host.input_devices() else { return Vec::new() };
    let mut all: Vec<MicrophoneInfo> = devices
        .filter_map(|device| {
            let id = device.id().ok()?;
            let name = device.description().ok()?.name().to_owned();
            Some(MicrophoneInfo { is_default: Some(&id) == default.as_ref(), id: id.to_string(), name })
        })
        .collect();
    all.sort_by_key(|mic| !mic.is_default);
    all
}

/// An open microphone: closed when dropped.
pub struct Microphone {
    _open: std_mpsc::Sender<()>,
}

impl Microphone {
    /// Opens the microphone `id`, or the system's default one when it is `None` or no longer
    /// there. Blocking.
    pub fn open(id: Option<&str>) -> Result<(Self, UnboundedReceiver<Sound>), Error> {
        let (sounds, receiver) = unbounded_channel();
        let (open, closed) = std_mpsc::channel::<()>();
        #[cfg(debug_assertions)]
        if let Some(file) = std::env::var_os("DJINIO_MIC_FILE") {
            recording::play(file.into(), sounds, closed)?;
            return Ok((Self { _open: open }, receiver));
        }
        let id = id.map(str::to_owned);
        let (ready, started) = std_mpsc::channel();
        std::thread::spawn(move || match stream(id.as_deref(), sounds) {
            Ok(stream) => {
                let _ = ready.send(Ok(()));
                // Until the microphone is dropped: nothing is ever sent.
                let _ = closed.recv();
                drop(stream);
            }
            Err(error) => {
                let _ = ready.send(Err(error));
            }
        });
        started.recv().map_err(|_| Error::Other("the sound system stopped".into()))??;
        Ok((Self { _open: open }, receiver))
    }
}

fn stream(id: Option<&str>, sounds: UnboundedSender<Sound>) -> Result<cpal::Stream, Error> {
    let host = cpal::default_host();
    let device = id
        .and_then(|id| host.device_by_id(&id.parse().ok()?))
        .or_else(|| host.default_input_device())
        .ok_or(Error::Missing)?;
    let config = device.default_input_config().map_err(explained)?;
    let format = config.sample_format();
    let ear = Ear {
        channels: usize::from(config.channels()).max(1),
        resampler: Resampler::new(config.sample_rate() as usize),
        sounds,
    };
    let config = config.into();
    let stream = match format {
        SampleFormat::F32 => listen::<f32>(&device, config, ear),
        SampleFormat::F64 => listen::<f64>(&device, config, ear),
        SampleFormat::I8 => listen::<i8>(&device, config, ear),
        SampleFormat::I16 => listen::<i16>(&device, config, ear),
        SampleFormat::I24 => listen::<cpal::I24>(&device, config, ear),
        SampleFormat::I32 => listen::<i32>(&device, config, ear),
        SampleFormat::U8 => listen::<u8>(&device, config, ear),
        SampleFormat::U16 => listen::<u16>(&device, config, ear),
        SampleFormat::U32 => listen::<u32>(&device, config, ear),
        other => return Err(Error::Other(other.to_string())),
    }?;
    stream.play().map_err(explained)?;
    Ok(stream)
}

fn listen<T>(device: &cpal::Device, config: cpal::StreamConfig, mut ear: Ear) -> Result<cpal::Stream, Error>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    let sounds = ear.sounds.clone();
    let lost = move |error: cpal::Error| {
        // It goes on by itself after these.
        if !matches!(error.kind(), ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
            let _ = sounds.send(Sound::Lost(explained(error)));
        }
    };
    device.build_input_stream(config, move |data: &[T], _: &_| ear.hear(data), lost, None).map_err(explained)
}

fn explained(error: cpal::Error) -> Error {
    match error.kind() {
        ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => Error::Missing,
        ErrorKind::PermissionDenied => Error::Refused,
        ErrorKind::DeviceBusy => Error::Busy,
        _ => Error::Other(error.to_string()),
    }
}

/// Makes one channel at 16 kHz of what the system gives.
struct Ear {
    channels: usize,
    resampler: Resampler,
    sounds: UnboundedSender<Sound>,
}

impl Ear {
    fn hear<T>(&mut self, data: &[T])
    where
        T: cpal::Sample,
        f32: cpal::FromSample<T>,
    {
        let share = 1.0 / self.channels as f32;
        let mono: Vec<f32> = data
            .chunks_exact(self.channels)
            .map(|frame| frame.iter().map(|sample| sample.to_sample::<f32>()).sum::<f32>() * share)
            .collect();
        let mut out = Vec::new();
        self.resampler.push(&mono, &mut out);
        if !out.is_empty() {
            let _ = self.sounds.send(Sound::Heard(out));
        }
    }
}

/// A recording in place of the microphone, at the speed it was spoken: to try dictation where
/// nobody speaks. Never in the released app.
#[cfg(debug_assertions)]
mod recording {
    use std::{
        path::PathBuf,
        sync::mpsc::{Receiver, RecvTimeoutError},
        time::{Duration, Instant},
    };

    use super::{Ear, Error, Resampler, UnboundedSender, Sound};

    const PIECE: Duration = Duration::from_millis(40);

    pub fn play(file: PathBuf, sounds: UnboundedSender<Sound>, closed: Receiver<()>) -> Result<(), Error> {
        let bytes = std::fs::read(&file).map_err(|error| Error::Other(error.to_string()))?;
        let (channels, rate, samples) = read(&bytes).ok_or_else(|| Error::Other("not a 16-bit WAV file".into()))?;
        let mut ear = Ear { channels, resampler: Resampler::new(rate), sounds };
        std::thread::spawn(move || {
            let step = rate * PIECE.as_millis() as usize / 1000 * channels;
            let mut pieces = samples.chunks(step);
            let silence = vec![0i16; step];
            let mut due = Instant::now();
            loop {
                ear.hear(pieces.next().unwrap_or(&silence));
                due += PIECE;
                match closed.recv_timeout(due.saturating_duration_since(Instant::now())) {
                    Err(RecvTimeoutError::Timeout) => {}
                    _ => return,
                }
            }
        });
        Ok(())
    }

    /// Channels, rate and samples.
    fn read(bytes: &[u8]) -> Option<(usize, usize, Vec<i16>)> {
        let short = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
        let long = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize);
        let (mut at, mut format) = (12, None);
        loop {
            let size = long(at + 4)?;
            match bytes.get(at..at + 4)? {
                b"fmt " if short(at + 8)? == 1 && short(at + 22)? == 16 => {
                    format = Some((usize::from(short(at + 10)?), long(at + 12)?));
                }
                b"data" => {
                    let (channels, rate) = format?;
                    let data = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
                    let samples = data.as_chunks().0.iter().map(|pair| i16::from_le_bytes(*pair)).collect();
                    return Some((channels, rate, samples));
                }
                _ => {}
            }
            at += 8 + size + size % 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_channels_become_one_between_minus_one_and_one() {
        let (sounds, mut receiver) = unbounded_channel();
        let mut ear = Ear { channels: 2, resampler: Resampler::new(crate::RATE), sounds };
        ear.hear(&[i16::MAX, i16::MAX, i16::MIN, i16::MIN, 16_384, 0]);
        let Ok(Sound::Heard(heard)) = receiver.try_recv() else { panic!("nothing heard") };
        for (sample, wanted) in heard.iter().zip([1.0, -1.0, 0.25]) {
            assert!((sample - wanted).abs() < 0.001, "{heard:?}");
        }
        assert_eq!(heard.len(), 3);
    }
}
