# Chat feature scope

Build a focused web chat app using selected Open WebUI frontend components and a Rust backend using River and SQLite. The first release should cover sign-in, saved conversations, streaming replies and attachments.

This document tracks product decisions. Feature IDs stay stable as the scope changes. The behaviors below are the acceptance criteria for the standalone app.

## Release priorities

Build the required features first. The build also includes forking (C14) and queueing (C15). The proposed defaults describe the intended baseline. Defer all remaining optional features until after v1.

## Required for v1

| ID | Feature | Expected behavior |
| --- | --- | --- |
| A1–A3 | Google sign-in only for Chat | Use Google OAuth with OpenID Connect. Let each invited person choose their own Google account, stay signed in across reloads and sign out. Do not offer passwords, registration forms or other ways to sign in to the app. |
| A4 | Invitations | The owner is the sole admin. In **Manage access**, the admin can add a Google email, copy the private link and revoke access. Only the owner and invited people can use the app. Revoking access ends sessions, stops running replies and pauses queues. |
| B1–B3 | Saved conversations | Start a chat, send messages and reopen it from the sidebar. Keep each user's history private. |
| B11 | Pin chats | Pin a chat above recent conversations. Unpin it to return it to the normal list. Remember the choice across sessions. |
| B12 | Archive chats | Hide an archived chat from the active sidebar. Let the user find it in an archive and restore it with its messages and attachments intact. |
| C4 | Streaming replies | Display the answer as it arrives. |
| C10 | **Edit assistant responses** | Edit a completed assistant message inline. Save the revised text or cancel the edit. Saved text persists after reload and is used as context for future replies. Saving an edit does not start a new generation. |
| C28, C29 | **Keep generating and reconnect** | Once the server accepts a message, switching chats, leaving the page, refreshing or closing the tab must not cancel the reply. Save the result in the original conversation. |
| E1, E7 | Chat attachments | Attach a file to a message and retain access to it when reopening the chat. See the attachment limits below. |
| E21 | **Upload progress** | Show a progress bar for each attachment in the composer. Display the percentage uploaded when measurable. If the total is unknown, show an active upload indicator. Mark each file as ready only when the server confirms it, and flag any failed upload on that file. |
| F24 | **Codex subscription** | Sign in once with an invited Google account. The server runs replies through the host’s Codex subscription. No additional login or API key is required by the app. |
| G10 | **Manual context compaction** | Use the current chat’s **…** menu in the sidebar and choose **Compact context** to free up context space before reaching the model limit. Keep the full saved conversation and attachments accessible. |
| I5 | **Model Context Protocol (MCP)** | Let the operator add an MCP server through backend code or configuration. Codex can call its enabled tools in chat without changes to the frontend. |

### C28, C29 · Leaving and returning to a chat

- Start a long reply in chat A, switch to chat B and send a message there. Both replies can progress independently. Each stays in its own conversation.
- Return to chat A or refresh its page while a reply is in progress. Show the text generated so far and keep displaying new text without resending the prompt.
- Return after generation ends. Show the saved reply once, or show the failure if the request failed.
- Selecting **Stop** explicitly cancels the active reply in that chat. Disconnecting the browser only stops live updates to that browser.

### F24 · Using a Codex subscription

- The operator signs in to Codex on the server. Everyone else needs an invitation and their own verified Google identity. They can type immediately after sign-in. The app has no public registration or anonymous access.
- Keep the operator’s login on the server. For every invited turn, require a temporary Codex thread with no inherited instructions, MCP or built-in tools. Replay only the signed-in person’s saved conversation and files. Confirm isolation before submitting any message.
- Explain subscription use in **Manage access** and the invited user’s composer. Invitations do not change workspace seats. Review [plan terms and capacity](../go-chat/README.md#subscription-and-trust) before inviting people.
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

Pending messages belong to their original chat when the user switches chats. C28 covers replies already in progress. Queued messages continue to run in order after leaving or refreshing the page.

## Current defaults

The [standalone build](../go-chat/README.md) starts with one owner and an empty invitation list.

| Area | Proposed scope |
| --- | --- |
| Account | Accept the configured owner and approved Gmail or Google Workspace addresses. Bind the first verified login to the Google subject. Display an initial and the email username. |
| History | Group by date, derive titles from the first prompt or filename, rename, delete, search titles and give each chat a stable URL. |
| Composer | Multiline input, Enter to send, Shift+Enter for a newline, automatic resizing and per-account drafts held in tab storage until logout or the tab closes. |
| Message actions | Copy, stop, retry, regenerate and edit/resend user messages. Auto-scroll while following a reply and offer a jump to the latest message. |
| Rendering | Markdown, tables, links, highlighted code with a copy button and expandable images. |
| Attachments | File picker, drag and drop, clipboard images, multiple files, previews, removal before sending and original downloads. Allow up to five PNG, JPEG or WebP images (8 MiB each) or UTF-8 text and source files (128 KiB each) per message. |
| Models | Show models available through the server’s Codex connection. Remember the last selection separately for each account. |
| Context | Use the [Codex app server](https://developers.openai.com/codex/app-server/) method `thread/compact/start` for the owner and a saved recap for invited users. Wait for the turn to finish before reporting success. Store the full conversation separately in SQLite. |
| Interface | Responsive layout, collapsible sidebar, system/light/dark themes and basic keyboard shortcuts. |
| Generation | A River worker runs each generation independently of the browser request. Store progress and final status in SQLite. Use server-sent events for live updates so a browser can reconnect to an existing reply (C29). |
| Codex integration | Have Rust communicate with a local [Codex app server](https://developers.openai.com/codex/app-server/) over standard input and output. Use ChatGPT authentication and keep credentials under Codex management. Run Codex separately from the web app’s working files, with built-in shell commands and file edits disabled. |
| MCP | Use [Codex MCP support](https://developers.openai.com/codex/mcp/) with a server-side TOML file selected by `MCP_CONFIG` for the owner. Enable only the servers and tools selected for Chat. If a tool requires approval that the app cannot collect, decline the call and tell the user. |
| Backend | Rust, Axum, SQLx, River, SQLite, embedded web assets and cleanup of unreferenced attachments. |

## Implementation choices

- Saving an assistant edit keeps later messages. Editing and resending a user message replaces subsequent turns after confirmation.
- The live provider is Codex with a ChatGPT login. Additional providers can wait.
- Keep chat data and file ownership in SQLite. Store file contents through Rust’s object_store crate on the local private volume. Verify integrity on read and preserve attachments across forks.

## Deferred beyond v1

- Full-text message search, folders, tags, temporary chats, and chat import or export. Title search stays in the baseline.
- Branch navigation, saved response variants, suggested follow-ups and message ratings. Forking a chat remains a separate feature.
- Context usage meters, advanced model controls, saved prompts and cross-chat memory. Manual compaction stays in v1.
- Server-side PDF extraction, OCR, Office document previews and a reusable file library.
- Usage dashboards, notifications and customizable shortcuts.
- Voice mode, dictation, read-aloud and audio or video generation.
- Other sign-in providers, password accounts and an admin console beyond the access list.
- Knowledge bases, document indexing and cloud drive integrations.
- Autonomous agents, remote terminals, code execution and scheduled automations.
- MCP settings, interactive tool approvals and a general-purpose tool editor.
- Multi-model comparisons, shared chats, channels, teams, notes and canvas.
