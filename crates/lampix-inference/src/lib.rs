//! Client for open-weight models served through an OpenAI-compatible API:
//! Ollama, LM Studio, llama.cpp (`llama-server`), vLLM, or any compatible endpoint.

mod chat;
mod endpoint;
mod sse;

pub use chat::{ChatEvent, ChatMessage, ChatRole, chat_stream};
pub use endpoint::{
    Endpoint, EndpointStatus, RuntimeKind, default_endpoints, discover, list_models, probe,
};

/// Errors from the inference client. Messages are shown to the user, hence in French.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("serveur injoignable : {}", error_chain(.0))]
    Http(#[from] reqwest::Error),
    #[error("le serveur a répondu {status} : {message}")]
    Status { status: u16, message: String },
    #[error("réponse illisible du serveur : {0}")]
    Invalid(String),
    #[error("erreur du serveur : {0}")]
    Server(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// `reqwest` hides the useful part ("connection refused"…) in the source chain.
fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(" : ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}
