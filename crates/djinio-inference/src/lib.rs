//! Client for open-weight models served through an OpenAI-compatible API:
//! Ollama, LM Studio, llama.cpp (`llama-server`), vLLM, or any compatible endpoint.

mod chat;
mod endpoint;
mod sight;
mod sse;
mod tools;
mod window;

use djinio_i18n::{pick, tr};

pub use chat::{
    ChatEvent, ChatMessage, ChatOptions, ChatOutcome, ChatPicture, ChatRole, Effort, Thinking, Usage, chat_stream,
    chat_stream_tools, chat_stream_with,
};
pub use endpoint::{
    Endpoint, EndpointStatus, RuntimeKind, default_endpoints, discover, list_models, probe,
};
pub use sight::sees_pictures;
pub use tools::{ToolCall, ToolSpec};
pub use window::{context_window, preload};

/// Errors from the inference client. Messages are shown to the user, in the
/// language of the moment they are displayed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    Http(#[from] reqwest::Error),
    Status { status: u16, message: String },
    Invalid(String),
    Server(String),
    /// The server or the model refused the tools sent with the request; the
    /// server's own message. Asking again without tools works.
    ToolsUnsupported(String),
    /// The model can't look at the pictures of the conversation; the server's own message.
    /// Asking again without them works.
    PicturesUnsupported(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::Http(error) => {
                let chain = error_chain(error);
                tr!("server unreachable: {chain}", "serveur injoignable : {chain}", "servidor inaccesible: {chain}")
            }
            Self::Status { status, message } => tr!(
                "the server returned {status}: {message}",
                "le serveur a répondu {status} : {message}",
                "el servidor respondió {status}: {message}",
            ),
            Self::Invalid(reason) => tr!(
                "unreadable response from the server: {reason}",
                "réponse illisible du serveur : {reason}",
                "respuesta ilegible del servidor: {reason}",
            ),
            Self::Server(message) => {
                tr!("server error: {message}", "erreur du serveur : {message}", "error del servidor: {message}")
            }
            Self::ToolsUnsupported(message) => tr!(
                "this model can't use tools: {message}",
                "ce modèle ne sait pas utiliser d'outils : {message}",
                "este modelo no puede usar herramientas: {message}",
            ),
            Self::PicturesUnsupported(message) => tr!(
                "this model can't read pictures: {message}",
                "ce modèle ne sait pas lire les images : {message}",
                "este modelo no puede leer imágenes: {message}",
            ),
        };
        f.write_str(&text)
    }
}

impl Error {
    /// The server refused because the conversation is longer than the model's context
    /// window. (Ollama never says so: it drops the oldest messages silently.)
    pub fn is_too_long(&self) -> bool {
        let (Self::Status { message, .. } | Self::Server(message)) = self else {
            return false;
        };
        let message = message.to_lowercase();
        // llama.cpp: "the request exceeds the available context size"; vLLM: "This model's
        // maximum context length is…"; LM Studio: "…when context the overflows", "n_ctx".
        ["context size", "context length", "context window", "context the overflows", "n_ctx", "n_keep"]
            .iter()
            .any(|words| message.contains(words))
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// `reqwest` hides the useful part ("connection refused"…) in the source chain.
fn error_chain(error: &dyn std::error::Error) -> String {
    let separator = pick(": ", " : ", ": ");
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(separator);
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use djinio_i18n::{Lang, with_lang};

    use super::*;

    #[test]
    fn knows_when_the_conversation_is_too_long() {
        let status = |message: &str| Error::Status { status: 400, message: message.into() };
        assert!(status("the request exceeds the available context size, try increasing it").is_too_long());
        assert!(status("This model's maximum context length is 4096 tokens.").is_too_long());
        assert!(Error::Server("Trying to keep the first 5000 tokens when context the overflows.".into()).is_too_long());
        assert!(!status("model not found").is_too_long());
        assert!(!Error::Invalid("context size".into()).is_too_long());
    }

    #[test]
    fn messages_follow_the_language() {
        let error = Error::Status { status: 404, message: "model not found".into() };
        assert_eq!(error.to_string(), "the server returned 404: model not found");
        assert_eq!(with_lang(Lang::Fr, || error.to_string()), "le serveur a répondu 404 : model not found");
        assert_eq!(with_lang(Lang::Es, || error.to_string()), "el servidor respondió 404: model not found");

        let error = Error::ToolsUnsupported("gemma does not support tools".into());
        assert_eq!(error.to_string(), "this model can't use tools: gemma does not support tools");
        assert_eq!(
            with_lang(Lang::Fr, || error.to_string()),
            "ce modèle ne sait pas utiliser d'outils : gemma does not support tools"
        );
        assert_eq!(
            with_lang(Lang::Es, || error.to_string()),
            "este modelo no puede usar herramientas: gemma does not support tools"
        );
    }
}
