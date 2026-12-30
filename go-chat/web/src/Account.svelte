<script>
  import { tick } from 'svelte';
  import { Check, Copy, UserRoundPlus, X } from '@lucide/svelte';
  let { account, api } = $props();
  let dialog = $state(),
    address = $state(),
    email = $state(''),
    members = $state([]),
    removing = $state(''),
    busy = $state(false),
    error = $state(''),
    copied = $state(false);

  export async function open() {
    error = removing = email = '';
    copied = false;
    dialog.showModal();
    await access();
    await tick();
    address?.focus();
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
</script>

<dialog bind:this={dialog} aria-labelledby="panel-title">
  <div class="row panel-head">
    <div class="mark"><UserRoundPlus /></div>
    <h2 id="panel-title">Manage access</h2>
    <button class="right" aria-label="Close dialog" onclick={() => dialog.close()}><X /></button>
  </div>
  <p>
    Only people you invite can sign in with Google. They see their own chats and use your Codex
    subscription for replies.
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
          This signs them out and stops their replies. Their saved chats stay on this server.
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
  {#if error}<div role="alert">{error}</div>{/if}
</dialog>
