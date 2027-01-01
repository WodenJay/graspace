# Do not inject hooks or extensions into agents

Graspace needs to know which conversation is active in a pane and whether the agent is working. We learn this only from what an agent already reports, such as terminal escape sequences and documented state output. We may set environment variables and use documented launch flags, but never install hooks or extensions or change the user's agent configuration.

## Considered Options

- **Load a hook or extension per launch**: rejected. It gives exact events, but it puts our code inside the user's agent, and Codex asks the user to trust hooks before they run.

## Consequences

- Each agent needs its own adapter, and some report less than others. On Windows we start Codex with `--no-daemon`, because its shared daemon hides which conversation a terminal shows. We start OpenCode with tabs off, so one terminal shows one conversation. When we can't tell which conversation is active, we leave it unknown instead of guessing.
- A new pi conversation has no id until its first message, so its row stays provisional until then.
