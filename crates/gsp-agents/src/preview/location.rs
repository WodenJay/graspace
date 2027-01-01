use serde_json::Value;
use std::path::PathBuf;

#[derive(Default)]
pub(crate) struct Location {
    pub(super) cwd: PathBuf,
    pub paths: Vec<PathBuf>,
}

impl Location {
    pub fn directory(&mut self, value: &Value) {
        if let Some(path) = value.as_str().filter(|path| local(path)) {
            self.cwd = path.into();
        }
    }

    pub fn file(&mut self, path: &str) {
        if local(path) {
            self.remember(self.cwd.join(path));
        }
    }

    // The repository may not be open yet. Keep recent distinct locations so
    // an unrelated path cannot erase the last useful clue.
    fn remember(&mut self, path: PathBuf) {
        self.paths.retain(|old| old != &path);
        if self.paths.len() == 256 {
            self.paths.remove(0);
        }
        self.paths.push(path);
    }

    pub fn tool(&mut self, name: &str, args: &Value, target: &str) {
        match name.to_ascii_lowercase().as_str() {
            "write" | "edit" | "multiedit" | "notebookedit" | "apply_patch" | "patch" => {
                self.file(target);
                if let Some(patch) = args["patchText"].as_str() {
                    for line in patch.lines() {
                        if let Some(path) = [
                            "*** Add File: ",
                            "*** Update File: ",
                            "*** Delete File: ",
                            "*** Move to: ",
                        ]
                        .iter()
                        .find_map(|prefix| line.strip_prefix(prefix))
                        {
                            self.file(path);
                        }
                    }
                }
            }
            "bash" | "shell" | "powershell" | "exec_command" | "shell_command" => {
                let dir = ["workdir", "cwd", "working_directory"]
                    .iter()
                    .find_map(|key| args[key].as_str())
                    .filter(|s| !s.is_empty());
                if dir.is_some_and(|s| !local(s)) {
                    return;
                }
                let mut path = self.cwd.join(dir.unwrap_or_default());
                let command = args["command"]
                    .as_str()
                    .or_else(|| args["cmd"].as_str())
                    .unwrap_or_default();
                if command.is_empty() && dir.is_none() {
                    return;
                }
                for step in command.split([';', '&', '|', '\n']) {
                    if let Some(destination) = directory(step) {
                        if !local(destination) {
                            return;
                        }
                        path.push(destination);
                    }
                }
                if !path.as_os_str().is_empty() {
                    self.remember(path);
                }
            }
            _ => {}
        }
    }
}

fn local(path: &str) -> bool {
    !path.is_empty() && !path.contains("://") && !path.starts_with(['$', '~', '%'])
}

// Recognize directory arguments, never evaluate recorded shell text.
fn directory(step: &str) -> Option<&str> {
    let (verb, args) = step.trim().split_once(char::is_whitespace)?;
    let args = args.trim_start();
    let arg = match verb.to_ascii_lowercase().as_str() {
        "cd" | "pushd" | "set-location" => args
            .strip_prefix("/d ")
            .or_else(|| args.strip_prefix("-Path "))
            .unwrap_or(args),
        "git" => args.strip_prefix("-C ")?,
        _ => return None,
    }
    .trim_start();
    match arg.chars().next()? {
        quote @ ('"' | '\'') => Some(arg[1..].split_once(quote)?.0),
        _ => arg.split_whitespace().next(),
    }
}
