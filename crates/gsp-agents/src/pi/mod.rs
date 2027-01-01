mod history;
mod preview;

mod resume;
use super::{Adapter, Report};
use crate::Resume;
use std::path::PathBuf;

pub struct Pi;
impl Adapter for Pi {
    fn titles_after_clear(&self) -> bool {
        true
    }
    fn stop_keys(&self) -> &'static [&'static [u8]] {
        &[b"\x03", b"\x03"]
    }
    fn paste_image(&self) -> Option<&'static [u8]> {
        Some(b"\x16")
    }
    fn npm_script(&self) -> &'static str {
        "/pi-coding-agent/dist/cli.js"
    }
    fn one_off(&self, args: &[String]) -> bool {
        let options = &[
            "--provider",
            "--model",
            "--thinking",
            "--models",
            "--api-key",
            "--session",
            "--session-dir",
            "--tools",
            "--system-prompt",
            "--append-system-prompt",
            "-e",
            "--extension",
        ];
        let commands = &["install", "remove", "update", "list", "config"];
        crate::one_off(
            args,
            options,
            commands,
            &["-p", "--print", "--list-models", "--export", "--mode"],
        )
    }
    fn required_commands(&self) -> &'static [&'static str] {
        &["pi", "node"]
    }
    fn history(&self, directory: Option<PathBuf>) -> Box<dyn crate::History> {
        Box::new(directory.map_or_else(
            history::Conversations::from_env,
            history::Conversations::in_agent_directory,
        ))
    }
    fn kind(&self) -> gsp_core::AgentKind {
        gsp_core::AgentKind(0)
    }
    fn parse(&self, osc: &str, workspace: &std::path::Path) -> Option<super::Report> {
        if let Some(body) = osc.strip_prefix("7577;") {
            return resume::parse(body);
        }
        let title = osc.strip_prefix("0;π - ")?;
        if title.trim().is_empty() || title.chars().any(char::is_control) {
            return None;
        }
        // A title may follow cd or /resume. Its folder is display text only.
        let known = workspace.file_name().and_then(|dir| dir.to_str());
        let parts = known
            .and_then(|dir| Some((title.strip_suffix(dir)?.strip_suffix(" - ")?, dir)))
            .or_else(|| title.rsplit_once(" - "));
        let name = if known == Some(title) {
            None
        } else if let Some((name, dir)) = parts {
            let name = name.trim();
            if name.is_empty() || dir.is_empty() {
                return None;
            }
            Some(name.chars().take(160).collect())
        } else {
            None
        };
        Some(super::Report::Title(name))
    }
    fn logo(&self) -> &'static [u8] {
        include_bytes!("logo.svg")
    }
    fn name(&self) -> &'static str {
        "pi"
    }
}
