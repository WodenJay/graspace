use serde::{Deserialize, Serialize};
use std::{fmt, io, path::PathBuf};

/// Why the daemon refused a request. Those the user can fix have a kind of
/// their own, so a window can explain them without parsing text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure {
    InvalidName,
    AgentNotFound,
    WorkspaceNotFound(PathBuf),
    ConversationNotFound,
    Other(String),
    WorkspaceConflict,
    SaveTargetMissing,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::InvalidName => f.write_str("Invalid name"),
            Self::AgentNotFound => f.write_str("Agent not found"),
            Self::WorkspaceNotFound(path) => write!(
                f,
                "Cannot open workspace: {}. Restore the folder and retry, or choose another workspace for a new session.",
                path.display()
            ),
            Self::ConversationNotFound => f.write_str(
                "Cannot find this conversation. Restore its history and retry, or start a new session.",
            ),
            Self::WorkspaceConflict => f.write_str("This folder already belongs to a workspace. Choose another folder."),
            Self::SaveTargetMissing => f.write_str("The file or its folder is missing."),
            Self::Other(detail) => f.write_str(detail),
        }
    }
}

impl std::error::Error for Failure {}

impl From<&str> for Failure {
    fn from(detail: &str) -> Self {
        Self::Other(detail.into())
    }
}

impl From<Failure> for io::Error {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::SaveTargetMissing => Self::new(io::ErrorKind::NotFound, failure),
            _ => Self::other(failure),
        }
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        error
            .downcast()
            .unwrap_or_else(|error| Self::Other(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_its_kind_inside_an_io_error() {
        let failure = Failure::WorkspaceNotFound("/w".into());
        assert_eq!(Failure::from(io::Error::from(failure.clone())), failure);
        let missing = io::Error::from(io::ErrorKind::NotFound);
        let detail = missing.to_string();
        assert_eq!(Failure::from(missing), Failure::Other(detail));
    }
}
