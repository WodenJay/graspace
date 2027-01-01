# Keep user data across updates

An update must never reset what Graspace stores. From v0.3.0 on, any later version can read the data of any earlier one, even when versions are skipped. This covers workspaces, sessions, saved terminal output and settings, and running terminals stay attached to their sessions. If a new version cannot read the data, the update is cancelled and the previous version continues with the data untouched. We never delete or replace a file because we cannot read it.

## Considered Options

- **Replace the format and start empty**: rejected. It needs no conversion code, but v0.3.0 did this and wiped the sidebar of someone at work, leaving their agents running out of sight.
- **Start empty and keep a backup**: rejected. Nothing is lost for good, but the user still loses their place and cannot restore it themselves.

## Consequences

- Every change to a stored format ships with a conversion, and conversions back to v0.3.0 stay in the code.
- A release is blocked unless data saved by earlier releases still loads.
- Data from before v0.3.0 is not converted.
