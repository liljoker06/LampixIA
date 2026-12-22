//! What a model is for. The hub lists every GGUF file there is: voices, videos and
//! embeddings too, that no chat can use.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelKind {
    /// Answers in text, whatever it reads. Also what is assumed when nothing tells.
    #[default]
    Text,
    /// Makes pictures.
    Image,
    /// A piece that image models need, nothing to run by itself (see `picture.rs`).
    Part,
    /// Writes down what is dictated: the Whisper models Djinio offers itself. Never what the
    /// hub finds, which come in other formats.
    Voice,
    /// Anything else: video, voice, speech recognition, embeddings…
    Other,
}

/// Tasks of Hugging Face that make something else than text or pictures.
const OTHER_TASKS: [&str; 30] = [
    "text-to-video", "image-to-video", "video-to-video", "image-text-to-video", "text-to-speech", "text-to-audio",
    "audio-to-audio", "automatic-speech-recognition", "audio-classification", "voice-activity-detection",
    "feature-extraction", "image-feature-extraction", "sentence-similarity", "text-ranking", "text-classification",
    "token-classification", "zero-shot-classification", "fill-mask", "image-classification",
    "zero-shot-image-classification", "image-segmentation", "mask-generation", "object-detection",
    "zero-shot-object-detection", "depth-estimation", "text-to-3d", "image-to-3d", "time-series-forecasting", "robotics",
    "tabular-classification",
];

/// How the headers of image models name their architecture, by its beginning.
const IMAGE_ARCHITECTURES: [&str; 18] = [
    "flux", "sd1", "sd2", "sd3", "sdxl", "qwen_image", "z_image", "lumina", "chroma", "hidream", "moss_image", "krea",
    "ideogram", "sana", "pixart", "kolors", "hunyuan_image", "stable-diffusion",
];

const OTHER_ARCHITECTURES: [&str; 16] = [
    "wan", "hyvid", "ltxv", "cosmos", "whisper", "parakeet", "bert", "nomic-bert", "jina-bert", "modern-bert", "neo-bert",
    "t5encoder", "clip", "wavtokenizer", "esrgan", "audiocpp",
];

impl ModelKind {
    /// From the task written on the model's page, else from the architecture in its file.
    pub fn of(task: Option<&str>, architecture: Option<&str>) -> Self {
        match task {
            Some("text-to-image" | "image-to-image" | "unconditional-image-generation") => return Self::Image,
            Some(task) if OTHER_TASKS.contains(&task) => return Self::Other,
            Some(_) => return Self::Text,
            None => {}
        }
        let architecture = architecture.unwrap_or_default().to_ascii_lowercase();
        if IMAGE_ARCHITECTURES.iter().any(|name| architecture.starts_with(name)) {
            Self::Image
        } else if OTHER_ARCHITECTURES.contains(&architecture.as_str())
            || architecture.split(['-', '_']).any(|word| matches!(word, "tts" | "asr"))
        {
            Self::Other
        } else {
            Self::Text
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_tells_first_then_the_file() {
        use ModelKind::*;
        for (task, architecture, kind) in [
            (Some("text-generation"), Some("qwen35"), Text),
            (Some("image-text-to-text"), None, Text),
            (Some("any-to-any"), Some("gemma4"), Text),
            (Some("a-task-of-tomorrow"), None, Text),
            (Some("text-to-image"), Some("qwen_image21"), Image),
            // Some files borrow the name of a video model.
            (Some("text-to-image"), Some("wan"), Image),
            (Some("image-to-video"), Some("wan"), Other),
            (Some("automatic-speech-recognition"), Some("whisper"), Other),
            (None, Some("qwen_image21"), Image),
            (None, Some("lumina2"), Image),
            (None, Some("qwen3-tts"), Other),
            (None, Some("qwen3_asr"), Other),
            (None, Some("bert"), Other),
            (None, Some("qwen3vl"), Text),
            (None, None, Text),
        ] {
            assert_eq!(ModelKind::of(task, architecture), kind, "{task:?} {architecture:?}");
        }
    }
}
