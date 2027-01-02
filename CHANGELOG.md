# Changelog

## v0.5.0

### Added

- Search across workspaces, preview files and edit them in tabs. Graspace restores open tabs and unsaved edits when you restart.
- Choose a worktree to browse without switching branches. In the file tree, create or rename files and folders, or move them to the trash.
- Customize the editor font, text size and line wrapping. Save manually, after a delay or when the editor loses focus.
- Open files directly from diffs and jump to a line and column from a terminal path.
- Explore branches, worktrees and commits in the Overview graph. Select a worktree or commit to review its files and diffs.

### Changed

- Overview groups sessions by worktree and shows the task, latest progress and current action for pi, Claude, Codex and OpenCode sessions.

### Fixed

- OpenCode sessions now recognize prompts even when OpenCode saves the message text separately.

## v0.4.1

### Added

- Updates can reuse the installed terminal runtime, so Graspace can remove old app versions without stopping active terminals.

### Changed

- Quick launch buttons in the workspace overview show icons only. Hover to see their names.

### Fixed

- Using `/exit` in pi keeps the conversation's saved output and no longer creates an extra terminal session.
- Remove the extra blank line between restored terminal history and live output.

## v0.4.0

### Added

- Reorder workspaces and pin sessions within each workspace.
- Choose two preferred agents or terminals for quick launch.
- Play a sound when an agent stops working.
- Automatically copy selected terminal text on mouse release.

### Changed

- Updates from v0.3.0 onward preserve workspaces, sessions, terminal output, settings and usage, even across skipped versions. Running terminals stay attached.
- If an update can't read your data, Graspace restores the previous version and leaves your files untouched.
- Focus rings appear only during keyboard navigation.

### Fixed

- Keep pi conversations resumable after slow exits.
- Hide Claude Code conversations containing only local commands.
- Clear the input draft when Ctrl+C interrupts a command.
- Ignore typing in ended terminal sessions.
- Detect idle Windows shells more reliably.
- Preserve history and notifications when an operation fails.

## v0.3.0

Updating clears workspaces, sessions and saved terminal output. Agent conversations stay on disk.

### Added

- Claude Code, Codex and OpenCode support, including history, resume and usage.
- Choose a default agent or terminal.
- Page and terminal scrollbars.

### Changed

- Sidebar prioritizes sessions that need you and dims ended sessions.
- Playground comes first, folded by default.

### Fixed

- Exiting an unused agent returns to a shell instead of offering Resume.
- Smoother terminal switching and resizing.
- Paste into Find works in ended sessions.

## v0.2.1

### Added

- Standard macOS menus and window shortcuts.
- Mouse wheel scrolling in `less`, `man` and similar tools.

### Changed

- On macOS, switch sessions with Ctrl+Tab or Ctrl+Shift+Tab.
- Update checks and downloads respect proxy settings.

### Fixed

- Desktop launches on macOS and Linux find pi through your shell.
- pi history, usage and resume work with `sessionDir`, symlinks and folder changes.
- Temporary save or connection failures no longer shut down Graspace.
- On Unix, closing the launching terminal no longer stops sessions.
- On macOS, Option characters and held letters work in the terminal.
- On Windows and Linux, Ctrl+C copies once, then interrupts.
- Excel cells paste as text instead of an image.

## v0.2.0

Updating from v0.1.0 clears the session list and resets your settings. Finish or quit running sessions first. Your pi conversations stay on disk and can be opened again from their workspace.

### Added

- Organize sessions by workspace. Each workspace is a folder that its sessions start in, and you can add one from your past pi conversations.
- Use the built-in Playground for throwaway sessions, and choose the folder it uses.
- See what needs you, what is working and past pi conversations on each workspace's overview. Resume any conversation from there.
- See your pi tokens and cost by day, model and workspace in Settings.
- Read the output of ended sessions until you remove them.
- Archive or remove whole workspaces, and undo removing a session.
- Choose from the monospace fonts installed on your computer and set the text size.
- Resize the sidebar. Graspace remembers its width.

### Changed

- Themes now cover the whole app, including the terminal. Pick a light and a dark theme, or follow your system.
- Workspaces replace session groups.
- New app icon, and a title bar that matches the rest of the app.

### Fixed

- Resumed sessions could miss a notification when they finished.
- Switching conversations could repeat a notification you had already seen.
- An update could be rolled back because the previous version was still shutting down.

## v0.1.0

First release, for Windows, macOS and Linux.

- Run pi and shell sessions side by side and switch between them in the sidebar.
- See which agents are working, done or waiting for you, and get a notification when one needs you.
- Pin, rename, group, archive and search sessions.
- Close the window without stopping anything, and resume conversations after a restart.
- Update from inside the app while your sessions keep running.
