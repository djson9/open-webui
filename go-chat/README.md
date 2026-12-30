# Chat

An invitation-only web chat using Rust, Axum, River, SQLite and the Codex app server. The Svelte client reuses Open WebUI's auto-sizing composer input. The standalone build has its own dependencies and embeds the compiled web assets in the Rust executable. Run the commands below from `go-chat/`.

[Feature scope](../docs/GO_CHAT_SCOPE.md) · [Implementation plan](../docs/GO_CHAT_PLAN.md) · [Open WebUI license](../LICENSE)

## Build

Use Rust 1.95 or later, Node 22.12 or later with npm, and a Codex CLI that supports `app-server`. The tested CLI is 0.180.0. Use a private data directory and run only one instance per database.

```sh
npm --prefix web ci
npm --prefix web run build
cargo build --locked --release
```

Rebuild the web assets before compiling Rust whenever the client changes. Node is only needed for the build and browser tests. Deploy the binary alongside the Codex CLI. Keep the repository license and notices with distributions.

## Sign-in and model access

1. Configure one **Web application** client for the server in [Google Auth Platform](https://console.cloud.google.com/auth/clients). Register `<CHAT_ORIGIN>/auth/callback` as the exact redirect URI. Choose an External audience when inviting people outside your organization. The app asks for only `openid email`, which falls under [Google’s exception for basic sign-in](https://support.google.com/cloud/answer/15549945?hl=en). Invitations are managed in Chat. Revisit the test audience before adding other Google scopes. See [Google’s client setup](https://developers.google.com/workspace/guides/create-credentials).
2. Supply `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` through the service environment. Keep both out of source control. The login page rechecks the server every 15 seconds while setup is pending. Individual users only choose their own Google account.
3. Sign in as the service operator with `codex login` using ChatGPT and confirm with `codex login status`. Only `CHAT_OWNER` can use this connection. Set a dedicated `CODEX_HOME` to separate the app’s history and settings from your interactive CLI.
4. Set the environment and start the binary. For local development, register the same loopback origin and callback with Google.

```sh
umask 077
export CHAT_OWNER=you@gmail.com
export CHAT_ORIGIN=http://127.0.0.1:8769
export CHAT_ADDR=127.0.0.1:8769
export CHAT_DB="$HOME/.go-chat/chat.sqlite"
export CHAT_WORK="$HOME/.go-chat/work"
mkdir -p "$CHAT_WORK"
./target/release/go-chat
```

For deployment, set `CHAT_ORIGIN` to the external HTTPS origin and proxy to the loopback listener. Preserve the Origin header, disable buffering on event streams and avoid logging OAuth callback URLs. Check `/healthz` for database connectivity and `/auth/status` for client configuration. An unauthenticated request to `/api/chats` must return 401.

### Invite and remove people

- The only admin is `CHAT_OWNER`. Open the sidebar, choose **Manage access**, enter a Gmail or Google Workspace address and choose **Add**. A person is listed as **Awaiting first sign-in** until the first successful sign-in changes their status to **Joined**. Copy the chat link and share it with the recipient yourself. Adding an address sends no email and does not grant network access.
- Each person signs in with their own Google account. On first use, the app binds the approved address to the stable Google subject. An address later assigned to another Google account cannot open the previous account’s history. Google must be [authoritative for the verified email](https://developers.google.com/identity/gsi/web/guides/verify-google-id-token). Changing `CHAT_OWNER` for an existing database fails closed.
- An invited person chooses **Connect Codex** and enters the displayed one-time code on [OpenAI’s device page](https://auth.openai.com/codex/device). The person needs their own eligible ChatGPT plan with [device sign-in available](https://developers.openai.com/codex/auth/). Only use a code started in your own session. Never send it to another person.
- The connection persists across app sign-outs. **Disconnect Codex** removes the local Codex profile, including cached credentials. Chats and attachments remain available. The next linked profile rebuilds context from saved messages.
- **Remove** followed by **Revoke** ends all sessions for that person, stops active replies, pauses pending messages and disconnects Codex. Reinviting that same Google identity restores their history and requires a new Codex connection.

### Authentication and isolation

The [openidconnect](https://docs.rs/openidconnect/4.1.1/openidconnect/) crate handles authorization code exchange with PKCE and verifies the signed Google ID token. Only `openid email` is requested. Each login uses a single-use state, a browser cookie, a nonce and a 10-minute expiry. If the window expires, use **Continue with Google** again in that browser. A failed callback keeps its error status and the app removes the old callback URL from browser history. The server checks the signature, issuer, audience, expiry, nonce, authorized party and verified address before creating a session. It discards Google tokens after sign-in.

[Axum middleware](https://docs.rs/axum/latest/axum/middleware/) checks the session on the API router, with separate owner and guest routes. Writes also require the expected Origin and account ID. [Axum Extra](https://docs.rs/axum-extra/latest/axum_extra/extract/cookie/struct.CookieJar.html) manages the HttpOnly, SameSite=Lax cookies. HTTPS adds Secure and the `__Host-` prefix. SQLite stores only a digest of the random session ID. Sessions last 30 days. Keep drafts in per-tab browser storage and clear them on logout.

Each guest connection has an isolated working directory, home, temporary directory and Codex credential store under `<CHAT_DB>.users/`. Never publish or commit this directory. The CLI stores guest credentials on the server. The operator must protect the host, database and backups. This deployment is for trusted users on a private network. Conversations are visible to the server operator at the filesystem level.

On macOS guest processes also run under the bundled `guest.sb` profile using `/usr/bin/sandbox-exec`. Use the standalone native Codex executable on the service PATH. The profile limits writes to the guest directory, restricts network access and blocks reads from other profiles, operator data and home directories. Other platforms need their own host isolation for a comparable boundary.

## MCP

Only the owner can use MCP. The operator controls allowed tools. Set `MCP_CONFIG` to an absolute path outside the repository. Give the server a name distinct from the existing CLI configuration. Supply an explicit nonempty `enabled_tools` list. The app disables the MCP entries in the user's main Codex config and adds the selected entries on each new Codex process. Built-in shell tools and plugins are disabled. Use trusted tools only. Interactive approval requests are declined.

For example, the included test server exposes a harmless sample code. Use the absolute path to this checkout.

```toml
[mcp_servers.chat_fixture]
command = "python3"
args = ["/absolute/path/to/go-chat/tests/mcp.py"]
enabled_tools = ["read_sample"]
```

Start a new chat and ask Codex to call `read_sample`. Expect `orchid-264`. Remove the entry and unset `MCP_CONFIG` to disable it. For a remote server use `url`, `bearer_token_env_var = "MCP_TOKEN_EXAMPLE"` and `enabled_tools`. Set the token in the service environment. Use environment references for all secrets since inline configuration is passed to the CLI in process arguments.

## Persistence and limits

- SQLite uses WAL mode and a busy timeout. River's SQLite driver is experimental. Jobs and their messages commit in the same immediate transaction. The worker pool allows four active chats. Pending sends run sequentially in their own chat and pause on failure or Stop.
- Browsers reconnect by reading the latest saved snapshot over server-sent events. Disconnecting never submits a new turn. A job recovered after interruption fails visibly if it already started. Retry is manual so an uncertain result never triggers an automatic second model request.
- Title generation uses the first 64 characters of the prompt or the first filename. Assistant edits keep later turns. Editing and resending a user prompt replaces the later turns after confirmation. Edits and forks rebuild the model history on the next turn. In the sidebar, choose **…** on the active chat and **Compact context**. Compaction keeps all saved messages.
- Limit uploads to five files per message. PNG, JPEG and WebP have an 8 MiB limit each. UTF-8 text and source files have a 128 KiB limit each. PDF extraction and other binary files are outside this build.
- [Garde](https://docs.rs/garde/) validates submitted actions and invitation addresses. The server checks file type, size and ownership separately.
- [object_store](https://docs.rs/object_store/) holds attachment bytes under `<CHAT_DB>.files/`. SQLite stores the owner, display name, type, size, checksum and state. On upgrade the server copies old SQLite blobs, verifies every byte, and only then removes the old row. If copying fails, keep both locations together and restart after correcting the error. Cleanup runs hourly and removes unreferenced attachments after 24 hours.
- Back up SQLite and the matching `<CHAT_DB>.files/` tree together. Pause writes for a consistent snapshot and use the SQLite online backup API or `.backup` command to include WAL data. Protect `<CHAT_DB>.users/` as credentials or leave it out and have guests reconnect. The Codex CLI keeps separate provider-side thread state under its home. Deleting an app conversation does not erase Codex's own history. Keep the database, host account, Codex home and backups private.

## Test

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
(cd web && npx playwright install chromium && npm test)
```

The tests use disposable SQLite files, a signed local OpenID Connect fixture and a Python 3 stdio double. Put OpenSSL 3 or later on PATH for ephemeral test keys. The browser fixture listens only on loopback port 18769 in a test build. Set `CHROMIUM_PATH` for an existing Chromium executable. Test-only endpoints are absent from release builds.

Opt-in checks use an authenticated Codex CLI. The subscription check sends two small real prompts, checks a text attachment and compacts a thread between turns, which uses plan capacity. The MCP check calls the local sample tool and verifies removal. The guest CLI check expects a fresh signed-out profile. The device check requests a real code, then cancels without completing authorization. Google discovery reads public metadata and keys.

```sh
cargo test --locked subscription -- --ignored
cargo test --locked mcp_tool -- --ignored
cargo test --locked isolated_cli -- --ignored
cargo test --locked device_handshake -- --ignored
cargo test --locked google_discovery -- --ignored
```
