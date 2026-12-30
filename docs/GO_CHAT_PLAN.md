# Chat implementation plan

See [the v1 scope](GO_CHAT_SCOPE.md). The standalone app lives under `go-chat/` on this branch. Keep its build independent of Python and the full upstream web application.

1. **Foundation.** Use Rust with Axum and the River Rust client. Keep the atomic database write and job insertion pattern from Create Go App. Store each user’s conversations, ordered turns, pending sends and generation state in SQLite with WAL enabled. Test migration reruns and concurrent writes against a disposable database.
2. **Identity and files.** Use Google OpenID Connect and Axum middleware. Allow the configured owner to invite and revoke other Google accounts. Check ownership on every request, including streams and attachment downloads. Validate requests with Garde. Store attachment metadata in SQLite and bytes in a local object_store directory. Test failed sign-in, session expiry, unauthorized access, type and size limits, attachment retention across forks, and safe restart during migration.
3. **Generation.** Commit the chat and job atomically. Run Codex independently of browser connections. Stream saved snapshots, support Stop, resume, edits and manual compaction. Test disconnects, queue ordering, cancellations and provider failures. Verify the Codex protocol and an opt-in MCP tool.
4. **Web client.** Embed a small Svelte client. Test the composer, Markdown, progress, search, pinning, archive, edits, forks, queueing, mobile navigation and themes using browser automation.
5. **Release.** Run the release build, Clippy, concurrency tests and browser checks. Install the service with private ingress, verify HTTPS and access controls, and publish a private walkthrough. Record any live checks still blocked by external credentials.

Resolve the sender’s Codex profile when a River worker claims a turn. The owner keeps their existing CLI login and MCP configuration. Invited users link their own ChatGPT accounts through the device flow. Never borrow the owner’s subscription when a guest is disconnected. Retain later turns after an assistant edit and rebuild the provider context on the next turn. Persist the queue across navigation and refresh. Pause it after a failed or stopped turn.

## Verification

The [standalone application](../go-chat/README.md) builds as a Rust release binary. Automated tests cover file ownership, session checks, upload limits, concurrent chats, pending jobs across restarts, cancellation and recovery. Browser tests use an isolated identity provider that signs short-lived ID tokens. They exercise two browser contexts, cross-account access, mobile linking, invalid tokens, logout and revocation during a reply.

Live Codex checks covered model discovery, revised context, manual compaction, an MCP tool, a fresh guest profile and the start of device sign-in. The deployed Google web client has one server callback. A fresh browser reached Google, cancelled the attempt and confirmed that reusing the state returns 403. Stale callbacks offer a new sign-in and clear the callback URL. The first live owner sign-in succeeded, binding the admin to a verified Google identity. The app rejects uninvited accounts, including when switching accounts in a previously authorized browser.
