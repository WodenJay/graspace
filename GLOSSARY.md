# Graspace

**Conversation rule:** When talking to the user, wrap each glossary term in double underscores, then wrap the result in a single pair of backticks, e.g. `__server__`, `__group__` or `__pin group__`. Leave ordinary words, literal quotes, code, commands and file paths unchanged.

## Language

**Session**:
One row in the sidebar, which can be pinned, renamed and given a **Project**. It is either an **Agent Session** or a **Terminal Session**.
_Avoid_: Chat, tab

**Agent Session**:
A **Session** that is one conversation inside an agent CLI. Starting a new conversation, such as with `/clear`, makes a new **Agent Session**.
_Avoid_: Conversation, thread

**Terminal Session**:
A **Session** that is a shell in which no agent conversation that Graspace recognizes has started yet.
_Avoid_: Shell session

**Pane**:
The area of the window that displays one **Session**.
_Avoid_: Panel, view

**Workspace**:
The directory on disk that a **Session** works in.
_Avoid_: Project, project folder, root

**Project**:
A user-named label on **Sessions**. Sessions with the same label are grouped together, whatever their **Workspaces**.
_Avoid_: Workspace, folder

**Unsorted**:
The sidebar section for **Sessions** that have no **Project** and are not pinned, ordered by latest activity.
_Avoid_: Recents, Inbox
