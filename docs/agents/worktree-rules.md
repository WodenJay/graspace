# Worktree Rules

## Branches and setup

- Use a worktree for a new branch. Never use `git switch`.
- Create new worktrees under `.worktrees/` in the main checkout.
- Read project-local skills and their references from the main checkout's `.pi/skills/`. Keep source edits and builds in the worktree.

## Windows checks

Run Cargo and UI checks from the worktree root through `pwsh -File scripts/cargo-worktree.ps1 <cargo args | ui-smoke [options]>`.

- Linked worktrees share `target/wt/`. On a switch, the wrapper compares crate contents and cleans only crates it cannot safely reuse. Cargo handles downstream rebuilds.
- Before pushing, run Clippy, the tests and the `ui-smoke` scenarios your change affects in the shared target.
- During iteration, use `test --lib <name>`, `test --test background -- preservation history` (exact names in `crates/gsp-daemon/tests/background.rs`; with raw Cargo use `-- --scenario preservation history`), or `ui-smoke -Name keyboard,default,notifications`. Omit the filters for the full suite. Run the full affected backend suite before committing.
- `test --test background` with optional `-- <names>` and `ui-smoke` copy binaries under the lock, then run outside it. Extra Cargo options use the normal locked path. Avoid `-p`: it resolves different dependency features and compiles a second copy.
- Reserve `-Isolated` for a suspected stale shared build. It compiles every crate again and uses several more GB.
- After `ui-smoke`, inspect the screenshots under the worktree's `target/ui-smoke/`.

If sccache reports `os error 206`, check `sccache --version`. Version 0.23.0 uses response files for long Rust commands. Short directories alone do not keep GPUI builds below the Windows limit.

## Finish the task

1. Review and locally verify the task. When committing a branch tip for CI, add `--trailer "CI-Base: $(git merge-base main HEAD)"` to `git commit`. This keeps unrelated work on local main out of the install decision. Without the trailer CI compares against remote main.
2. Push only the finished task branch. Push CI includes installation and upgrade tests when needed; reserve manual dispatch for standalone installation checks. Skip push and CI if the entire task diff (`git diff --no-renames --name-only main...HEAD`) matches `on.push.paths-ignore` in `.github/workflows/ci.yml` (root `*.md` and `docs/**`).
3. Run `pwsh -File scripts/watch-ci.ps1` before syncing local main. On the first failed job, start fixing immediately. Other platforms keep running: use `-WaitAll -Commit <pushed-sha>` to collect remaining failures before pushing fixes. Repeat until the exact task SHA passes. If a rerun passes, still find and fix the original failure. If a docs-only follow-up on a code task triggered no push run, use `gh workflow run ci.yml --ref <branch>` and watch with `-Dispatch` instead.
4. For linked issues, complete **Done** in [issue-tracker.md](issue-tracker.md). Report the tested SHA and CI link or exemption. Leave the worktree and branch for an explicit merge request.

## After merging

Remove the worktree and delete its branch locally and on GitHub. On Windows, follow the cleanup below first.

## Windows cleanup

Before removing a worktree, run `pwsh -File scripts/cargo-worktree.ps1 -Isolated clean` from its root. This also removes its intermediate files under `target/<8-digit hex ID>/` in the main checkout. Avoid running `cargo clean` in the main checkout while worktrees are building: it clears all of those directories.
