use gsp_core::Status;
use markdown::mdast::Node;
use serde_json::Value;

#[derive(Default)]
pub(super) struct Preview {
    last: Option<String>,
    tools: Vec<(String, String)>,
}

impl Preview {
    pub fn assistant(&mut self, line: &[u8]) {
        let Ok(entry) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        let content = &entry["message"]["content"];
        let mut text = content.as_str().unwrap_or_default().to_owned();
        for part in content.as_array().into_iter().flatten() {
            match part["type"].as_str() {
                Some("text") => {
                    text.push('\n');
                    text.push_str(part["text"].as_str().unwrap_or_default());
                }
                Some("toolCall") => {
                    if let (Some(id), Some(name)) = (part["id"].as_str(), part["name"].as_str()) {
                        let args = &part["arguments"];
                        let target = args["path"]
                            .as_str()
                            .or_else(|| args["command"].as_str())
                            .unwrap_or_default();
                        let action = format!("{name} {target}");
                        self.tools.push((
                            id.into(),
                            action
                                .lines()
                                .next()
                                .unwrap_or_default()
                                .trim()
                                .chars()
                                .take(240)
                                .collect(),
                        ));
                    }
                }
                _ => {}
            }
        }
        if !text.trim().is_empty() {
            self.last = plain_tail(&text);
        }
    }

    pub fn result(&mut self, id: &str) {
        self.tools.retain(|(key, _)| key != id);
    }

    pub fn detail(&self, status: Status) -> Option<&str> {
        match status {
            Status::Working => self.tools.last().map(|(_, action)| action.as_str()),
            Status::None => self.last.as_ref()?.lines().next_back(),
            Status::Blocked | Status::Done => self.last.as_deref(),
        }
    }
}

pub(super) fn plain_tail(message: &str) -> Option<String> {
    let tree = markdown::to_mdast(message, &markdown::ParseOptions::gfm()).ok()?;
    let mut text = String::new();
    prose(&tree, &mut text);
    let mut lines: Vec<_> = text
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(3)
        .collect();
    lines.reverse();
    let tail = lines.join("\n");
    let start = tail.char_indices().rev().nth(511).map_or(0, |(i, _)| i);
    (!tail.is_empty()).then(|| tail[start..].to_owned())
}

fn prose(node: &Node, text: &mut String) {
    match node {
        Node::Text(t) => text.push_str(&t.value),
        Node::InlineCode(t) => text.push_str(&t.value),
        Node::Break(_) => text.push('\n'),
        _ => {
            for child in node.children().into_iter().flatten() {
                prose(child, text);
            }
            if matches!(
                node,
                Node::Paragraph(_) | Node::Heading(_) | Node::TableRow(_)
            ) {
                text.push('\n');
            }
        }
    }
}
