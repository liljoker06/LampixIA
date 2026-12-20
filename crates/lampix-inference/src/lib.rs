//! Client for open-weight models served through an OpenAI-compatible API:
//! Ollama, LM Studio, llama.cpp (`llama-server`), vLLM, or any compatible endpoint.

mod chat;
mod endpoint;
mod sse;
mod tools;

use lampix_i18n::{pick, tr};

pub use chat::{ChatEvent, ChatMessage, ChatOutcome, ChatRole, chat_stream, chat_stream_tools};
pub use endpoint::{
    Endpoint, EndpointStatus, RuntimeKind, default_endpoints, discover, list_models, probe,
};
pub use tools::{ToolCall, ToolSpec};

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
        };
        f.write_str(&text)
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
    use lampix_i18n::{Lang, with_lang};

    use super::*;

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
