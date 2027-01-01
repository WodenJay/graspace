# Graspace

## Development Rules

- Follow `CODING_STANDARDS.md` when writing code.
- Before creating or switching branches or working with worktrees, read `docs/agents/worktree-rules.md`. For worktree implementation (including /implement-worktree), follow **Finish the task** there through branch CI and linked issue closure.
- Follow /caveman-commit skill for commit messages.
- Before completing a Rust task, run `cargo fmt --all` and `cargo clippy --all-targets --all-features -- -D warnings`.
- Test Windows locally. Test Linux and macOS only in GitHub Actions, never in local WSL or VMs.
- For agents: do NOT change or create `README.md`.
- Add or change a `GLOSSARY.md` term only after discussing it with the user and getting their explicit approval.

## Agent skills

- Issue tracker: Follow `docs/agents/issue-tracker.md` when writing specs, managing tickets, or completing issue-linked work (`gh`, `WodenJay/graspace`).
- Triage labels: The five default labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.
- Domain docs: Single-context: `GLOSSARY.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.
