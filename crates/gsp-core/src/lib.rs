use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone)]
pub struct Session {
    pub id: u64,
    pub workspace: PathBuf,
    pub terminal: String,
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    Sessions,
    Create(PathBuf),
    QuitAll,
    // A new installer talks to the previous daemon. Keep this wire index stable.
    PrepareUpgrade,
}

#[derive(Serialize, Deserialize)]
pub enum Reply {
    Sessions(Vec<Session>),
    Created(Session),
    Stopped,
}

pub type Response = Result<Reply, String>;
