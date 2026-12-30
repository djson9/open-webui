# Go Chat feature scope

Build a focused web chat app using selected Open WebUI frontend components and a Go backend based on Create Go App. The first release should cover sign-in, saved conversations, streaming replies and attachments.

This document tracks product decisions. Feature IDs stay stable as the scope changes. The behaviors below are acceptance criteria to work toward, not a list of implemented features.

## Release priorities

Build the required features first. Forking (C14) and queueing (C15) are the next two priorities if time permits. The proposed defaults describe the intended baseline. Defer all remaining optional features until after v1.

## Required for v1

| ID | Feature | Expected behavior |
| --- | --- | --- |
| A1–A3 | Google sign-in only for Go Chat | Use Google OAuth with OpenID Connect. Stay signed in across reloads and support logout. Do not offer passwords, registration forms or other ways to sign in to the app. |
| B1–B3 | Saved conversations | Start a chat, send messages and reopen it from the sidebar. Keep each user's history private. |
| B11 | Pin chats | Pin a chat above recent conversations. Unpin it to return it to the normal list. Remember the choice across sessions. |
| B12 | Archive chats | Hide an archived chat from the active sidebar. Let the user find it in an archive and restore it with its messages and attachments intact. |
| C4 | Streaming replies | Display the answer as it arrives. |
| C10 | **Edit assistant responses** | Edit a completed assistant message inline. Save the revised text or cancel the edit. Saved text persists after reload and is used as context for future replies. Saving an edit does not start a new generation. |
| C28, C29 | **Keep generating and reconnect** | Once the server accepts a message, switching chats, leaving the page, refreshing or closing the tab must not cancel the reply. Save the result in the original conversation. |
| E1, E7 | Chat attachments | Attach a file to a message and retain access to it when reopening the chat. Supported formats are still open. |
| E21 | **Upload progress** | Show a progress bar for each attachment in the composer. Display the percentage uploaded when measurable. If the total is unknown, show an active upload indicator. Mark each file as ready only when the server confirms it, and flag any failed upload on that file. |
| F24 | **Codex subscription** | Let the owner send and stream replies using the Codex access included in their ChatGPT plan. No OpenAI API key is required. |
| G10 | **Manual context compaction** | Choose **Compact context** in the current chat to free up context space before reaching the model limit. Keep the full saved conversation and attachments accessible. |
| I5 | **Model Context Protocol (MCP)** | Let the operator add an MCP server through backend code or configuration. Codex can call its enabled tools in chat without changes to the frontend. |

### C28, C29 · Leaving and returning to a chat

- Start a long reply in chat A, switch to chat B and send a message there. Both replies can progress independently. Each stays in its own conversation.
- Return to chat A or refresh its page while a reply is in progress. Show the text generated so far and keep displaying new text without resending the prompt.
- Return after generation ends. Show the saved reply once, or show the failure if the request failed.
- Selecting **Stop** explicitly cancels the active reply in that chat. Disconnecting the browser only stops live updates to that browser.

### F24 · Using a Codex subscription

- Sign in to Go Chat with Google. Connect Codex separately using its [ChatGPT sign-in flow](https://developers.openai.com/codex/auth/). Only the linked Google account can use that connection.
- With no API key configured, start a Codex conversation, receive a streamed reply and send a follow-up that uses the saved conversation, including any edits made under C10.
- Keep replies running across navigation as described in C28. A browser reconnect must never submit a second Codex turn.
- If sign-in expires or the plan reaches a usage limit, explain what happened. Never switch automatically to paid API usage.

### G10 · Compacting a conversation

- Show progress while compaction runs. Prevent duplicate requests and report success or failure in the same chat.
- Use the compacted context for the next reply, including after reopening the chat. Keep the original messages, saved edits and attachments available in the chat history.
- If compaction fails, keep the previous context available and allow a retry.

### I5 · Adding MCP tools

- Document how to register a server, enable a tool and verify it works. Restarting the service after a configuration change is fine for v1.
- Verify that Codex can call a test tool and use its result in a reply. Disable the tool and verify it is unavailable in a new chat.
- Keep credentials on the server. A missing or unavailable MCP server should leave ordinary chat usable.

## Wanted for v1

These are useful additions to the first release. The details below propose the smallest version of each.

### C14 · Fork from any message

- Offer **Fork from here** on both user and assistant messages, including earlier turns.
- Create a separate, saved chat containing the history up to and including the selected message. Keep the attachments for those messages available in the new chat.
- Open the new chat ready for input. Leave the original chat intact.
- Keep edits and deletions independent. Deleting the original must not break attachments in the fork.

A separate chat is enough. This feature does not require a branch navigator or multiple response versions within one chat.

### C15 · Queue messages while a reply is streaming

- Keep the composer usable during generation. Sending adds the message and its attachments to a visible queue for that chat.
- Process queued messages in order, one at a time. Each turn uses the preceding completed reply as context.
- Allow removal of a pending message before it sends.
- If generation fails or the user presses Stop, pause the queue so they can retry or resume deliberately.

Pending messages belong to their original chat when the user switches chats. C28 covers replies already in progress. Whether queued messages should start automatically after the user leaves the page remains open.

## Proposed defaults

These recommendations are open for revision.

| Area | Proposed scope |
| --- | --- |
| Account | Isolate data by Google account. Show the Google name and avatar. Support an optional email or domain allowlist. |
| History | Group by date, generate titles, rename, delete, search titles and give each chat a stable URL. |
| Composer | Multiline input, Enter to send, Shift+Enter for a newline, automatic resizing and local drafts. |
| Message actions | Copy, stop, retry, regenerate and edit/resend user messages. Auto-scroll while following a reply and offer a jump to the latest message. |
| Rendering | Markdown, tables, links, highlighted code with a copy button and expandable images. |
| Attachments | File picker, drag and drop, clipboard images, multiple files, previews, removal before sending and original downloads. Start with images, plain text, source code and provider-supported PDFs. Enforce file size and type limits. |
| Models | Show models available through the connected Codex account. Remember the last selection. |
| Context | Use the [Codex app server](https://developers.openai.com/codex/app-server/) method `thread/compact/start` for G10. Wait for the turn to finish before reporting success. Store the full conversation separately in PostgreSQL. |
| Interface | Responsive layout, collapsible sidebar, system/light/dark themes and basic keyboard shortcuts. |
| Generation | Go runs each generation independently of the browser request. Store progress and final status in PostgreSQL. Use server-sent events for live updates so a browser can reconnect to an existing reply (C29). |
| Codex integration | Have Go communicate with a local [Codex app server](https://developers.openai.com/codex/app-server/) over standard input and output. Use ChatGPT authentication and keep credentials under Codex management. Run Codex separately from the web app’s working files, with built-in shell commands and file edits disabled. |
| MCP | Use [Codex MCP support](https://developers.openai.com/codex/mcp/) with a dedicated server-side `config.toml`. Go can generate the server entries at startup. Enable only the servers and tools selected for Go Chat. If a tool requires approval that the app cannot collect, decline the call and tell the user. |
| Backend | Go HTTP handlers, PostgreSQL, sqlc, Goose, embedded static frontend, local file storage and cleanup of unused files. |

## Open decisions

- **Access** — Which Google accounts should be allowed to sign in?
- **Editing history** — When editing an earlier turn, should later turns remain visible, be replaced or move into a separate chat?
- **Queue lifetime** — After a refresh or tab close, should pending messages send automatically, wait for confirmation or be discarded?
- **Attachments** — Which upload limits and file formats should we support with the available Codex models?
- **Additional providers** — Is a configurable OpenAI-compatible API endpoint also needed at launch?

## Deferred beyond v1

- Full-text message search, folders, tags, temporary chats, and chat import or export. Title search stays in the baseline.
- Branch navigation, saved response variants, suggested follow-ups and message ratings. Forking a chat remains a separate feature.
- Context usage meters, advanced model controls, saved prompts and cross-chat memory. Manual compaction stays in v1.
- Server-side PDF extraction, OCR, Office document previews and a reusable file library.
- Usage dashboards, notifications and customizable shortcuts.
- Voice mode, dictation, read-aloud and audio or video generation.
- Other sign-in providers, password accounts and an admin console.
- Knowledge bases, document indexing and cloud drive integrations.
- Autonomous agents, remote terminals, code execution and scheduled automations.
- MCP settings, interactive tool approvals and a general-purpose tool editor.
- Multi-model comparisons, shared chats, channels, teams, notes and canvas.
