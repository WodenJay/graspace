# Graspace

**Conversation rule:** When talking to the user, wrap each glossary term in double underscores, then wrap the result in a single pair of backticks, e.g. `__server__`, `__group__` or `__pin group__`. Leave ordinary words, literal quotes, code, commands and file paths unchanged.

## Language

**Session**:
One row in the **Sidebar**, which can be pinned and renamed. It belongs to exactly one **Workspace** and is either an **Agent Session** or a **Terminal Session**.
_Avoid_: Chat, tab

**Agent Session**:
A **Session** with an agent CLI open in it, or with an agent conversation to resume. It holds at most one conversation: starting a new one, such as with `/clear`, makes a new **Agent Session**.
_Avoid_: Conversation, thread

**Terminal Session**:
A **Session** that is a shell with no agent CLI open in it and no agent conversation to resume.
_Avoid_: Shell session

**Pane**:
The area of the window that displays one **Session**.
_Avoid_: Panel, view

**Sidebar**:
The strip on the left of the window that lists **Workspaces**. It is in either **Agent Mode** or **Editor Mode**.
_Avoid_: Navigation, left panel

**Agent Mode**:
The state of the **Sidebar** in which each **Workspace** lists its open **Sessions**.
_Avoid_: Session mode, chat mode

**Editor Mode**:
The state of the **Sidebar** in which each **Workspace** lists its files, to view them or make small edits.
_Avoid_: File mode, IDE mode

**Quick Search**:
The box over the window that finds and opens a **Session**, open or archived, in **Agent Mode**, or a file in **Editor Mode**.
_Avoid_: Search, command palette, finder

**Workspace**:
A directory in the **Sidebar** that its **Sessions** start in. A directory has at most one **Workspace**.
_Avoid_: Project, folder, root

**Overview**:
The page for one **Workspace**. It shows the state of its open **Sessions** first, then its past agent conversations. For a git repository, it also shows its **Worktrees**. For a repository on GitHub, it also shows its issues, pull requests, workflow runs and releases.
_Avoid_: Home, dashboard

**Worktree**:
A git working tree of the repository a **Workspace** is in, including the main one. An **Agent Session** counts as working in the one where it last changed a file or ran a command.
_Avoid_: Checkout, branch

**Playground**:
The built-in **Workspace** for throwaway **Sessions**, which uses a temporary directory by default.
_Avoid_: Unsorted, Inbox, scratch
