<script>
  import { onDestroy, tick } from 'svelte';
  import {
    ArrowUpRight,
    Check,
    Copy,
    Link,
    LoaderCircle,
    Unplug,
    UserRoundPlus,
    X
  } from '@lucide/svelte';

  let { account, api, request } = $props();
  let dialog = $state(),
    address = $state(),
    email = $state(''),
    members = $state([]),
    removing = $state(''),
    busy = $state(false),
    controller,
    code = $state(''),
    error = $state(''),
    copied = $state(false);

  export async function open() {
    error = code = removing = email = '';
    copied = false;
    dialog.showModal();
    if (account.admin) {
      await access();
      await tick();
      address?.focus();
    } else if (!account.linked) await connect();
  }

  async function access(data) {
    busy = true;
    error = '';
    try {
      members = await api('members', data);
      if (data?.allow) email = '';
      removing = '';
    } catch (e) {
      error = e.message;
    } finally {
      busy = false;
    }
  }

  async function copy(value) {
    try {
      await navigator.clipboard.writeText(value);
      copied = true;
      setTimeout(() => (copied = false), 2000);
    } catch {
      error = 'Select and copy the text instead.';
    }
  }

  async function disconnect() {
    busy = true;
    try {
      await api('codex/disconnect', {});
      location.reload();
    } catch (e) {
      error = e.message;
    } finally {
      busy = false;
    }
  }

  async function connect() {
    error = code = '';
    busy = true;
    const abort = new AbortController();
    controller = abort;
    try {
      const response = await request('codex/connect', {}, abort.signal);
      const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
      let pending = '';
      while (true) {
        const { value, done } = await reader.read();
        if (done) throw Error('Connection closed. Try again.');
        const lines = (pending + value).split('\n');
        pending = lines.pop();
        for (const line of lines) {
          if (!line.trim()) continue;
          const event = JSON.parse(line);
          if (event.code) code = event.code;
          if (event.linked) {
            location.reload();
            return;
          }
          if (event.linked === false) throw Error('Sign-in expired or was declined. Try again.');
        }
      }
    } catch (e) {
      if (!abort.signal.aborted) {
        code = '';
        error = e.message;
      }
    } finally {
      if (controller === abort) busy = false;
    }
  }

  function cancel() {
    controller?.abort();
    code = '';
  }
  onDestroy(cancel);
</script>

<dialog bind:this={dialog} aria-labelledby="panel-title" onclose={cancel}>
  <div class="row panel-head">
    <div class="mark">
      {#if account.admin}<UserRoundPlus />{:else if account.linked}<Unplug />{:else}<Link />{/if}
    </div>
    <h2 id="panel-title">
      {account.admin ? 'Manage access' : account.linked ? 'Disconnect Codex?' : 'Connect Codex'}
    </h2>
    <button class="right" aria-label="Close dialog" onclick={() => dialog.close()}><X /></button>
  </div>

  {#if account.admin}
    <p>
      Only the Google accounts listed here can sign in. Add a Gmail or Google Workspace address to
      invite someone. Each person sees only their own chats.
    </p>
    <form
      class="row"
      onsubmit={(e) => {
        e.preventDefault();
        if (!busy) access({ email, allow: true });
      }}
    >
      <input
        type="email"
        placeholder="name@gmail.com"
        aria-label="Google email address"
        autocomplete="off"
        required
        maxlength="254"
        bind:value={email}
        bind:this={address}
      />
      <button class="primary" disabled={busy || !email.trim()}>Add</button>
    </form>
    <div class="member-list">
      <div class="row member">
        <span title={account.email}>{account.email}</span>
        <small class="right badge">Admin</small>
      </div>
      {#each members as m (m.email)}
        <div class="row member">
          <div class="member-identity">
            <span title={m.email}>{m.email}</span>
            <small>{m.joined ? 'Joined' : 'Awaiting first sign-in'}</small>
          </div>
          {#if removing === m.email}
            <button class="right" onclick={() => (removing = '')}>Cancel</button>
            <button
              class="danger"
              disabled={busy}
              onclick={() => access({ email: m.email, allow: false })}
            >
              Revoke
            </button>
          {:else}
            <button
              class="right"
              aria-label={'Remove ' + m.email}
              disabled={busy}
              onclick={() => (removing = m.email)}
            >
              Remove
            </button>
          {/if}
        </div>
        {#if removing === m.email}
          <p class="notice">
            This signs them out, stops replies and disconnects Codex. Their saved chats stay on this
            server.
          </p>
        {/if}
      {/each}
    </div>
    <div class="share-box">
      <p>
        Copy the link and send it to the person you added. Chat doesn’t send email. They also need
        access to this network.
      </p>
      <div class="row">
        <span>{location.origin}</span>
        <button class="right" onclick={() => copy(location.origin + '/')}>
          {#if copied}<Check />Copied{:else}<Copy />Copy link{/if}
        </button>
      </div>
    </div>
  {:else if account.linked}
    <p>
      Disconnect your ChatGPT subscription from <strong>{account.email}</strong> on this server. Your
      chats and attachments will stay here.
    </p>
    <div class="row">
      <button class="right" onclick={() => dialog.close()}>Cancel</button>
      <button class="primary" disabled={busy} onclick={disconnect}>Disconnect</button>
    </div>
  {:else}
    {#if code}
      <p>
        Open OpenAI’s device page and enter this one-time code. Use your own ChatGPT account and
        keep this code private.
      </p>
      <div class="row code-box">
        <strong>{code}</strong>
        <button class="right" aria-label="Copy code" onclick={() => copy(code)}>
          {#if copied}<Check />{:else}<Copy />{/if}
        </button>
      </div>
      <a
        class="primary"
        href="https://auth.openai.com/codex/device"
        target="_blank"
        rel="noreferrer noopener"
      >
        Open OpenAI <ArrowUpRight />
      </a>
      <p class="row waiting" role="status"><LoaderCircle class="spin" />Waiting for sign-in…</p>
    {:else if busy}
      <p class="row" role="status"><LoaderCircle class="spin" />Requesting a one-time code…</p>
    {:else}
      <button class="primary" onclick={connect}>Try again</button>
    {/if}
  {/if}
  {#if error}<div role="alert">{error}</div>{/if}
</dialog>
