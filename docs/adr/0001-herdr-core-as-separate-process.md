# Run herdr-core as a separate process beside our own daemon

Sessions must keep running after the GUI closes, so herdr-core owns every shell and agent process. We bundle a pinned herdr-core binary and talk to it over its RPC. Our own daemon owns the tray icon, notifications and the session, project and pin records, because herdr-core has none of these and deletes finished terminals after a while.

## Considered Options

- **Link herdr-core as a library**: rejected. Inside the GUI, tasks would die with the window. Its bundled Ghostty build also conflicts with ours in one Cargo graph, and only its wire API is documented for clients.
- **Fork herdr-core and add the tray and records**: rejected. One process fewer, but we would have to merge every upstream release ourselves.

## Consequences

- Two background processes start and quit together, and "Quit All" stops both.
- If our daemon crashes, running tasks are not affected.
