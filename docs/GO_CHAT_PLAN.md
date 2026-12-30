# Go Chat implementation plan

See [the v1 scope](GO_CHAT_SCOPE.md). The standalone app lives under `go-chat/` on this branch. Keep its build independent of Python and the full upstream web application.

1. **Foundation.** Use Rust with Axum and the River Rust client. Keep the atomic database write and job insertion pattern from Create Go App. Store each owner's conversations, ordered turns, pending sends and generation state in SQLite with WAL enabled. Test migration reruns and concurrent writes against a disposable database.
2. **Identity and files.** Restrict Google login to the configured owner. Check ownership on every request. Test failed sign-in, session expiry, unauthorized access, type and size limits, and attachment retention across forks.
3. **Generation.** Commit the chat and job atomically. Run Codex independently of browser connections. Stream saved snapshots, support Stop, resume, edits and manual compaction. Test disconnects, queue ordering, cancellations and provider failures. Verify the Codex protocol and an opt-in MCP tool.
4. **Web client.** Embed a small Svelte client. Test the composer, Markdown, progress, search, pinning, archive, edits, forks, queueing, mobile navigation and themes using browser automation.
5. **Release.** Run the release build, Clippy, concurrency tests and browser checks. Install the service with private ingress, verify HTTPS and access controls, and publish a private walkthrough. Record any live checks still blocked by external credentials.

Use the linked owner's subscription only. Retain later turns after an assistant edit and rebuild the provider context on the next turn. Persist the queue across navigation and refresh. Pause it after a failed or stopped turn.


## Verification

The [standalone application](../go-chat/README.md) builds as a Rust release binary. Local tests exercise file ownership, session checks, upload limits, concurrent chats, restart with pending jobs, cancellation and recovery after errors. Browser automation uses an isolated identity provider. Live Codex checks cover model discovery, revised context, manual compaction and an MCP tool. Live Google sign-in still needs a web client and a registered callback.
