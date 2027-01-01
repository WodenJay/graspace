# Worktree Rules

## Branches and setup

- Use a worktree for a new branch. Never use `git switch`.
- Create new worktrees under `.worktrees/` in the main checkout.
- Read project-local skills and their references from the main checkout's `.pi/skills/`. Keep source edits and builds in the worktree.

## Windows checks

Run Cargo and UI checks from the worktree root through `pwsh -File scripts/cargo-worktree.ps1 <cargo args | ui-smoke [options]>`.

- Linked worktrees share `target/wt/`. On a switch, the wrapper compares crate contents and cleans only crates it cannot safely reuse. Cargo handles downstream rebuilds.
- Before pushing, run Clippy, the tests and the `ui-smoke` scenarios your change affects in the shared target.
- Narrow a run by target or test name, e.g. `test --test background` or `test --lib <name>`. `-p` resolves different dependency features and compiles a second copy of those dependencies.
- Reserve `-Isolated` for a suspected stale shared build. It compiles every crate again and uses several more GB.
- After `ui-smoke`, inspect the screenshots under the worktree's `target/ui-smoke/`.

If sccache reports `os error 206`, check `sccache --version`. Version 0.23.0 uses response files for long Rust commands. Short directories alone do not keep GPUI builds below the Windows limit.

## Linux and macOS checks

Push only finished, locally checked work. Verify branch CI for the task SHA before syncing local main. Fix all failures together before pushing again. Skip push and CI if the entire task diff (`git diff --no-renames --name-only main...HEAD`) matches `on.push.paths-ignore` in `.github/workflows/ci.yml` (root `*.md` and `docs/**`).

For pre-merge installation or upgrade checks, run `gh workflow run ci.yml --ref <branch>` and verify the run for the pushed SHA.

After merging, remove the worktree and delete its branch locally and on GitHub. On Windows, follow the cleanup below first.

## Windows cleanup

Before removing a worktree, run `pwsh -File scripts/cargo-worktree.ps1 -Isolated clean` from its root. This also removes its intermediate files under `target/<8-digit hex ID>/` in the main checkout. Avoid running `cargo clean` in the main checkout while worktrees are building: it clears all of those directories.
