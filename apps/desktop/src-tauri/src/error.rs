use serde::{Serialize, Serializer};

/// Error returned by commands: the UI receives the message, causes included,
/// written in the current language when the command returns.
#[derive(Debug)]
pub struct CmdError(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for CmdError {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

impl Serialize for CmdError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("{:#}", self.0))
    }
}

pub type CmdResult<T> = Result<T, CmdError>;
