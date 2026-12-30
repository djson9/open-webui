# Go Chat

A single-owner web chat using Rust, Axum, River, SQLite and the Codex app server. The Svelte client reuses Open WebUI's auto-sizing composer input. The standalone build has its own dependencies and embeds the compiled web assets in the Rust executable. Run the commands below from `go-chat/`.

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

1. Create a **Web application** client in [Google Auth Platform](https://console.cloud.google.com/auth/clients) with `<CHAT_ORIGIN>/auth/callback` as the exact authorized redirect URI. Configure the branding and audience for the owner's account. For a testing audience, add the owner as a test user.
2. Supply `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` through the service environment. Keep both out of source control. The login page indicates setup is pending when either is missing. The app checks the Google UserInfo response for the configured verified email and stores only a digest of the random session ID. Sessions last 30 days.
3. As the service account, use `codex login` with ChatGPT and confirm with `codex login status`. Codex manages its own credentials. Use a dedicated `CODEX_HOME` if you want separate Codex history and settings. Never put a model API key or Codex session in the browser.
4. Set the environment and start the binary. For local development, register the same loopback origin and callback with Google.

```sh
umask 077
export CHAT_OWNER=you@example.org
export CHAT_ORIGIN=http://127.0.0.1:8769
export CHAT_ADDR=127.0.0.1:8769
export CHAT_DB="$HOME/.go-chat/chat.sqlite"
export CHAT_WORK="$HOME/.go-chat/work"
mkdir -p "$CHAT_WORK"
./target/release/go-chat
```

For deployment, set `CHAT_ORIGIN` to the external HTTPS origin and proxy to the loopback listener. Preserve the Origin header, disable buffering on event streams and avoid logging OAuth callback URLs. Check `/healthz` for database connectivity and `/auth/status` for client configuration. An unauthenticated request to `/api/chats` must return 401.

## MCP

The operator controls allowed tools. Set `MCP_CONFIG` to an absolute path outside the repository. Give the server a name distinct from the existing CLI configuration. Supply an explicit nonempty `enabled_tools` list. The app disables the MCP entries in the user's main Codex config and adds the selected entries on each new Codex process. Built-in shell tools and plugins are disabled. Use trusted tools only. Interactive approval requests are declined.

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
- Title generation uses the first 64 characters of the prompt or the first filename. Assistant edits keep later turns. Editing and resending a user prompt replaces the later turns after confirmation. Edits and forks rebuild the model history on the next turn. Manual compaction keeps all stored messages.
- Limit uploads to five files per message. PNG, JPEG and WebP have an 8 MiB limit each. UTF-8 text and source files have a 128 KiB limit each. PDF extraction and other binary files are outside this build.
- Attachments share the local SQLite database. Cleanup removes unreferenced files older than 24 hours each hour. Use SQLite's online backup API or `.backup` command, including while WAL is active. The Codex CLI keeps separate provider-side thread state under its home. Deleting an app conversation does not erase Codex's own history. Keep the database, host account, Codex home and backups private.

## Test

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
(cd web && npx playwright install chromium && npm test)
```

The tests use disposable SQLite files, a local OAuth fixture and a Python 3 stdio double. The browser fixture listens only on loopback port 18769 in a test build. Set `CHROMIUM_PATH` for an existing Chromium executable. Test-only endpoints are absent from release builds.

Opt-in checks use an authenticated Codex CLI. The subscription check sends a small real prompt and compacts a thread, which uses plan capacity. The MCP check calls the local sample tool and verifies removal.

```sh
cargo test --locked subscription -- --ignored
cargo test --locked mcp_tool -- --ignored
```
