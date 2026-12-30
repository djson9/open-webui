<script>
  import { onMount, tick } from 'svelte';
  import {
    Users,
    Link,
    Unplug,
    PanelLeft,
    SquarePen,
    Search,
    Pin,
    PinOff,
    Archive,
    ArchiveRestore,
    Ellipsis,
    Trash2,
    Pencil,
    ArrowUp,
    ArrowDown,
    Plus,
    Square,
    X,
    Copy,
    GitFork,
    RefreshCw,
    LogOut,
    Sun,
    Moon,
    Monitor,
    FileText,
    Check,
    ChevronDown,
    Layers,
    CornerDownRight,
    LoaderCircle,
    ArrowRight
  } from '@lucide/svelte';
  import Account from './Account.svelte';
  import Textarea from './Textarea.svelte';
  import Markdown from './Markdown.svelte';

  // Successful sign-ins redirect home. On rejection remove OAuth parameters
  // before session checks, reloads or browser history can reuse this URL.
  function signInResult() {
    if (location.pathname === '/auth/callback' || location.pathname === '/auth/login') {
      const result = location.pathname === '/auth/callback' ? 'invalid' : 'unavailable';
      window.history.replaceState({}, '', '/');
      return result;
    }
    return new URL(location.href).searchParams.get('login');
  }

  let configured = $state(null),
    loading = $state(true),
    account = $state(),
    panel = $state(),
    loginResult = signInResult(),
    history = $state.raw([]),
    chat = $state.raw(null),
    menu = $state(''),
    archive = $state(false),
    query = $state(''),
    models = $state([]),
    model = $state(''),
    theme = $state(localStorage.theme || 'system');
  let input = $state(''),
    files = $state([]),
    switching = $state(false),
    saving = $state(false),
    err = $state(''),
    copied = $state(''),
    editing = $state(''),
    edit = $state(''),
    preview = $state(''),
    drag = $state(false);
  let small = $state(matchMedia('(max-width:760px)').matches),
    sidebar = $state(!matchMedia('(max-width:760px)').matches),
    scrollbox = $state(),
    picker = $state(),
    search = $state(),
    stick = $state(true),
    events,
    nav = 0,
    uploads = {};
  let key = () => chat?.id || 'new';
  let draft = (k) => 'draft:' + account.id + ':' + k;
  const clearDrafts = () => {
    for (const k of Object.keys(sessionStorage))
      if (k.startsWith('draft:')) sessionStorage.removeItem(k);
  };
  let icons = { system: Monitor, light: Sun, dark: Moon };
  function group(h) {
    if (h.pinned && !archive) return 'Pinned';
    let d = new Date();
    d.setHours(0, 0, 0, 0);
    let days = (+d - h.updated * 1000) / 86400000;
    return days <= 0
      ? 'Today'
      : days <= 1
        ? 'Yesterday'
        : days <= 7
          ? 'Previous 7 days'
          : 'Earlier';
  }
  function fail(e) {
    err = e.message || String(e);
  }
  function leave() {
    events?.close();
    clearDrafts();
    account = null;
    location.replace('/');
  }
  async function request(path, data, signal) {
    const headers = account ? { 'X-Chat-Account': account.id } : {};
    if (data) headers['content-type'] = 'application/json';
    const r = await fetch('/api/' + path, {
      method: data ? 'POST' : 'GET',
      headers,
      body: data ? JSON.stringify(data) : undefined,
      signal
    });
    if (r.status === 401) {
      if (account) leave();
      throw Error('Sign in to continue.');
    }
    if (!r.ok) throw Error((await r.text()).slice(0, 350) || 'This request is unavailable.');
    return r;
  }
  async function api(path, data) {
    const r = await request(path, data);
    return r.status === 204 ? null : r.json();
  }
  async function refresh() {
    history = await api('chats');
  }
  async function checkSetup() {
    try {
      const r = await fetch('/auth/status', { cache: 'no-store' });
      if (!r.ok) throw Error();
      configured = (await r.json()).configured === true;
    } catch {
      configured = null;
    }
  }
  async function checkSession() {
    if (!account) {
      if (!loading && !configured && !document.hidden) await checkSetup();
      return;
    }
    try {
      const current = await api('me');
      if (current.linked !== account?.linked) location.reload();
    } catch {
      // A 401 already clears the page. Keep work intact during a network outage.
    }
  }
  async function init() {
    try {
      account = await api('me');
      model = localStorage.getItem('model:' + account.id) || '';
      if (account.linked)
        api('models')
          .then((ms) => {
            models = ms;
            if (!ms.includes(model)) model = ms[0] || '';
          })
          .catch(fail);
      await Promise.all([refresh(), navigate(location.pathname.split('/')[2] || '', false)]);
    } catch (e) {
      if (account) fail(e);
      else {
        clearDrafts();
        await checkSetup();
      }
    } finally {
      loading = false;
    }
  }
  function focus() {
    document.getElementById('prompt')?.focus();
  }
  async function bottom() {
    await tick();
    if (scrollbox) scrollbox.scrollTop = scrollbox.scrollHeight;
  }
  async function navigate(k = '', push = true) {
    const request = ++nav;
    switching = !!k;
    events?.close();
    events = null;
    menu = '';
    err = '';
    editing = '';
    stick = true;
    chat = null;
    if (small) sidebar = false;
    if (push) window.history.pushState({}, '', k ? '/c/' + k : '/');
    input = sessionStorage.getItem(draft(k || 'new')) || '';
    files = uploads[k || 'new'] || [];
    if (k) {
      try {
        let next = await api('chat/' + k);
        if (request !== nav) return;
        commit(next);
        archive = next.archived;
      } catch (e) {
        fail(e);
        return;
      } finally {
        if (request === nav) switching = false;
      }
    } else {
      archive = false;
      query = '';
    }
    await bottom();
    if (!small) focus();
  }
  function commit(next) {
    if (chat?.id === next.id && chat.revision > next.revision) return;
    chat = next;
    if (stick) bottom();
    if (!next.run) {
      events?.close();
      events = null;
      return;
    }
    if (events?.readyState === 0 || events?.readyState === 1) return;
    let stream = new EventSource('/api/chat/' + next.id + '/events');
    events = stream;
    stream.onmessage = (e) => {
      if (stream !== events || key() !== next.id) return;
      const c = JSON.parse(e.data);
      commit(c);
      if (!c.run) refresh().catch(fail);
    };
    stream.onerror = () => {
      if (stream.readyState === 2) {
        stream.close();
        if (events === stream) err = 'Connection lost. Reload to reconnect.';
      }
    };
  }
  async function action(op, data = {}, k = key()) {
    menu = '';
    err = '';
    const request = nav;
    try {
      const c = await api('chat/' + k, { op, ...data });
      if (request === nav) {
        if (op === 'fork' || k === 'new') await navigate(c.id);
        else if (op === 'delete' && key() === k) await navigate();
        else if (k === key()) {
          commit(c);
          if (op === 'archive') archive = c.archived;
        }
        editing = '';
      }
      await refresh().catch(fail);
      return true;
    } catch (e) {
      fail(e);
      return false;
    }
  }
  async function send() {
    if (!valid) return;
    const k = key(),
      text = input,
      batch = files;
    saving = true;
    stick = true;
    input = '';
    files = [];
    uploads[k] = [];
    sessionStorage.removeItem(draft(k));
    const ok = await action('send', { text, model, files: batch.map((f) => f.id) }, k);
    if (!ok && account) {
      uploads[k] = batch;
      sessionStorage.setItem(draft(k), text);
      if (k === key()) {
        input = text;
        files = batch;
      }
    }
    for (const f of ok ? batch : []) if (f.preview) URL.revokeObjectURL(f.preview);
    saving = false;
    await tick();
    focus();
  }
  function keydown(e) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      send();
    }
  }
  function add(list) {
    if (!account?.linked) return;
    const k = key();
    for (let file of Array.from(list)) {
      if (saving) return;
      if (files.length >= 5) {
        err = 'Up to five files per message.';
        break;
      }
      const xhr = new XMLHttpRequest();
      const row = $state({
        name: file.name,
        progress: null,
        xhr,
        preview: /^image\/(png|jpeg|webp)$/.test(file.type) ? URL.createObjectURL(file) : null
      });
      files = [...files, row];
      uploads[k] = files;
      let update = () => {
        if (k === key()) files = [...files];
      };
      xhr.upload.onprogress = (e) => {
        row.progress = e.lengthComputable ? Math.floor((e.loaded / e.total) * 100) : null;
        update();
      };
      xhr.onload = () => {
        if (xhr.status === 401) return leave();
        if (xhr.status === 200) Object.assign(row, JSON.parse(xhr.responseText));
        else row.error = xhr.responseText || 'Upload failed';
        update();
      };
      xhr.onerror = () => {
        row.error = 'Upload failed';
        update();
      };
      const form = new FormData();
      form.append('file', file);
      xhr.open('POST', '/api/files');
      xhr.setRequestHeader('X-Chat-Account', account.id);
      xhr.send(form);
    }
  }
  function remove(f) {
    f.xhr?.abort();
    if (f.preview) URL.revokeObjectURL(f.preview);
    files = files.filter((x) => x !== f);
    uploads[key()] = files;
  }
  function paste(e) {
    if (e.clipboardData.files.length) {
      e.preventDefault();
      add(e.clipboardData.files);
    }
  }
  function shortcuts(e) {
    if (document.querySelector('dialog[open]')) return;
    if (e.key === 'Escape') {
      preview = '';
      editing = '';
      menu = '';
      if (small) sidebar = false;
    }
    if (!account || !(e.metaKey || e.ctrlKey)) return;
    if (e.key === 'k') {
      e.preventDefault();
      sidebar = true;
      tick().then(() => search.focus());
    }
    if (e.shiftKey && e.key.toLowerCase() === 'o') {
      e.preventDefault();
      navigate();
    }
  }
  async function copy(m) {
    try {
      await navigator.clipboard.writeText(m.text);
      copied = m.id;
      setTimeout(() => (copied = ''), 1300);
    } catch (e) {
      fail(e);
    }
  }
  function saveEdit(m) {
    if (m.role === 'user' && !confirm('Resend this message and replace all later replies?')) return;
    action('edit', { id: m.id, text: edit });
  }
  function rename(h) {
    const text = prompt('Conversation title', h.title);
    if (text?.trim()) action('rename', { text }, h.id);
  }
  onMount(() => {
    init();
    const verify = setInterval(checkSession, 15000);
    const channel = new BroadcastChannel('go-chat');
    channel.onmessage = checkSession;
    window.addEventListener('pageshow', checkSession);
    const timer = setInterval(() => {
      if (account && history.some((h) => h.run && h.id !== key())) refresh().catch(fail);
    }, 4000);
    return () => {
      events?.close();
      clearInterval(timer);
      clearInterval(verify);
      channel.close();
      window.removeEventListener('pageshow', checkSession);
    };
  });
  $effect(() => {
    document.documentElement.dataset.theme = theme;
  });
  $effect(() => {
    document.title = chat?.title ? chat.title + ' · Chat' : 'Chat';
  });
  let valid = $derived(
    account?.linked &&
      !!(input.trim() || files.length) &&
      files.every((f) => f.id) &&
      !saving &&
      !switching
  );
  let visible = $derived(
    history.filter(
      (h) => h.archived === archive && h.title.toLowerCase().includes(query.toLowerCase())
    )
  );
  let groups = $derived(
    ['Pinned', 'Today', 'Yesterday', 'Previous 7 days', 'Earlier']
      .map((label) => ({ label, rows: visible.filter((h) => group(h) === label) }))
      .filter((g) => g.rows.length)
  );
</script>

<svelte:window
  onfocus={checkSession}
  onpopstate={() => account && navigate(location.pathname.split('/')[2] || '', false)}
  onkeydown={shortcuts}
  onclick={() => (menu = '')}
  onresize={() => {
    const now = innerWidth <= 760;
    if (now !== small) {
      small = now;
      sidebar = !small;
    }
  }}
/>
{#if loading}<div class="login"><LoaderCircle class="spin" /></div>
{:else if !account}
  <div class="login">
    <span class="brand"><Layers size={26} /></span>
    <h1>Chat</h1>
    {#if configured}
      {#if loginResult === 'denied'}<p role="alert">
          This Google account doesn’t have access. Use an invited Gmail or Google Workspace address.
        </p>
      {:else if loginResult === 'invalid'}<p role="alert">
          This sign-in link has expired or is invalid. Start again with Google.
        </p>
      {:else if loginResult === 'unavailable'}<p role="alert">
          Couldn’t start Google sign-in. Please try again in a moment.
        </p>
      {:else if loginResult === 'cancelled'}<p role="status">
          Google sign-in was cancelled. You can try again.
        </p>
      {:else if loginResult === 'failed'}<p role="alert">
          Google sign-in couldn’t be verified. Please try again.
        </p>
      {:else}<p>Sign in with your invited Google account.</p>{/if}
      <a href="/auth/login" class="primary">
        Continue with Google <ArrowRight size={17} />
      </a>
    {:else}
      <p role="status">
        {#if configured === false}
          The administrator needs to connect a Google OAuth web client. Sign-in will appear here
          automatically.
        {:else}
          Can’t reach the sign-in service. We’ll keep trying.
        {/if}
      </p>
      <button class="primary" onclick={checkSetup}>
        Check again <RefreshCw />
      </button>{/if}
  </div>
{:else}
  <Account bind:this={panel} {account} {api} {request} />
  {#if sidebar}
    {#if small}<button
        class="backdrop"
        aria-label="Dismiss sidebar"
        onclick={() => (sidebar = false)}
      ></button>{/if}
    {const ThemeIcon = $derived(icons[theme])}
    <aside>
      <div class="row head">
        <b class="brand"><Layers size={19} /></b><strong>Chat</strong><button
          class="right"
          aria-label="Close sidebar"
          onclick={() => (sidebar = false)}
        >
          <PanelLeft />
        </button>
      </div>
      <button class="new" aria-label="New chat" onclick={() => navigate()}>
        <SquarePen />New chat <kbd>⇧ ⌘ O</kbd>
      </button>
      <label class="search">
        <Search /><input
          type="search"
          placeholder="Search chats"
          aria-label="Search chats"
          bind:this={search}
          bind:value={query}
        /><kbd>⌘ K</kbd>
      </label>
      {#if archive}<button class="nav" onclick={() => (archive = false)}>← All chats</button>{/if}
      <div class="list">
        {#each groups as g}
          <h4>{g.label === 'Pinned' ? 'Pinned' : g.label}</h4>
          {#each g.rows as h (h.id)}
            <div class={['entry', { active: h.id === chat?.id }]}>
              <button class="title" onclick={() => navigate(h.id)}>
                {#if h.run}<LoaderCircle class="spin" size={14} />{/if}<span>{h.title}</span>
              </button>
              <button
                class="more"
                aria-label={'Actions for ' + h.title}
                aria-expanded={menu === h.id}
                onclick={(e) => {
                  e.stopPropagation();
                  menu = menu === h.id ? '' : h.id;
                  if (menu)
                    tick().then(() =>
                      document.querySelector('.popup')?.scrollIntoView({ block: 'nearest' })
                    );
                }}
              >
                <Ellipsis />
              </button>
              {#if menu === h.id}
                <div class="popup">
                  <button onclick={() => action('pin', {}, h.id)}>
                    {#if h.pinned}<PinOff />Unpin{:else}<Pin />Pin{/if}
                  </button>
                  <button onclick={() => rename(h)}><Pencil />Rename</button>
                  {#if account.linked && chat?.id === h.id}
                    <button
                      disabled={!!chat.run}
                      onclick={() => {
                        if (small) sidebar = false;
                        action('compact', {}, h.id);
                      }}
                    >
                      <Layers />Compact context
                    </button>
                  {/if}
                  <button onclick={() => action('archive', {}, h.id)}>
                    {#if archive}<ArchiveRestore />Restore{:else}<Archive />Archive{/if}
                  </button>
                  <button
                    class="danger"
                    onclick={() =>
                      confirm('Delete this conversation?') && action('delete', {}, h.id)}
                  >
                    <Trash2 />Delete
                  </button>
                </div>
              {/if}
            </div>
          {/each}
        {:else}<p class="hint">
            {query
              ? 'No matching chats'
              : archive
                ? 'No archived chats'
                : 'Your chats will appear here.'}
          </p>
        {/each}
      </div>
      <button
        class={['nav', { active: archive }]}
        onclick={() => {
          archive = !archive;
          query = '';
        }}
      >
        <Archive />Archived chats
      </button>
      {#if account.admin}
        <button class="nav" onclick={() => panel.open()}><Users />Manage access</button>
      {:else if account.linked}
        <button class="nav" onclick={() => panel.open()}><Unplug />Disconnect Codex</button>
      {/if}
      <div class="row account">
        <b>{account.email[0].toUpperCase()}</b><span title={account.email}>
          {account.email.split('@')[0]}
        </span><button
          class="right"
          title={'Theme · ' + theme}
          aria-label="Change theme"
          onclick={() =>
            (localStorage.theme = theme =
              theme === 'system' ? 'light' : theme === 'light' ? 'dark' : 'system')}
        >
          <ThemeIcon />
        </button><button
          aria-label="Sign out"
          onclick={async () => {
            try {
              await api('logout', {});
              const channel = new BroadcastChannel('go-chat');
              channel.postMessage('logout');
              channel.close();
              leave();
            } catch (e) {
              fail(e);
            }
          }}
        >
          <LogOut />
        </button>
      </div>
    </aside>
  {/if}
  <main
    class={{ empty: !chat, drag }}
    ondragover={(e) => {
      e.preventDefault();
      drag = true;
    }}
    ondragleave={() => (drag = false)}
    ondrop={(e) => {
      e.preventDefault();
      drag = false;
      add(e.dataTransfer.files);
    }}
  >
    <header>
      {#if !sidebar}<button aria-label="Open sidebar" onclick={() => (sidebar = true)}>
          <PanelLeft />
        </button>{/if}
      {#if account.linked}<label class="model">
          <select
            aria-label="Model"
            bind:value={model}
            onchange={(e) => localStorage.setItem('model:' + account.id, e.target.value)}
          >
            {#if !models.length}<option value={model}>
                {model || 'Codex'}
              </option>{/if}{#each models as m}<option value={m}>{m}</option>{/each}
          </select><ChevronDown size={15} />
        </label>{/if}
      <button
        class="right"
        title="New chat"
        aria-label="Start new conversation"
        onclick={() => navigate()}
      >
        <SquarePen />
      </button>
    </header>
    {#if chat}
      <div
        class="transcript"
        bind:this={scrollbox}
        onscroll={(event) => {
          const box = event.currentTarget;
          if (box === scrollbox) stick = box.scrollHeight - box.scrollTop - box.clientHeight < 90;
        }}
      >
        <section>
          {#each chat.messages as m, i (m.id)}
            {const mine = $derived(m.role === 'user')}
            {const live = $derived(chat.kind === 'reply' && i === chat.messages.length - 1)}
            <article class={{ mine }}>
              {#if !mine}<div class="byline">
                  <b class="brand"><Layers size={14} /></b>{m.model || 'Codex'}
                </div>{/if}
              {#if m.files?.length}<div class="files">
                  {#each m.files as f}
                    {#if f.mime.startsWith('image/')}<button
                        onclick={() => (preview = '/api/files/' + f.id)}
                      >
                        <img src={'/api/files/' + f.id} alt={f.name} />
                      </button>{:else}<a download={f.name} href={'/api/files/' + f.id}>
                        <FileText />{f.name}
                      </a>{/if}
                  {/each}
                </div>{/if}
              {#if editing === m.id}
                <div class="edit">
                  <textarea aria-label="Edit message" rows="6" bind:value={edit}></textarea>
                  <div class="row">
                    <button class="right" onclick={() => (editing = '')}>Cancel</button><button
                      class="primary"
                      disabled={!edit.trim()}
                      onclick={() => saveEdit(m)}
                    >
                      {mine ? 'Save and resend' : 'Save'}
                    </button>
                  </div>
                </div>
              {:else}
                {#if mine}{#if m.text}<div class="bubble">{m.text}</div>{/if}
                {:else if m.text}<Markdown text={m.text} />
                {:else if live}<div class="status"><LoaderCircle class="spin" />Thinking…</div>{/if}
                {#if !live}<div class="tools">
                    <button title="Copy" aria-label="Copy message" onclick={() => copy(m)}>
                      {#if copied === m.id}<Check />{:else}<Copy />{/if}
                    </button>
                    <button
                      title="Edit"
                      aria-label={mine ? 'Edit prompt' : 'Edit response'}
                      disabled={!!chat.run || (mine && !account.linked)}
                      onclick={() => {
                        editing = m.id;
                        edit = m.text;
                      }}
                    >
                      <Pencil />
                    </button>
                    <button
                      title="Fork from here"
                      aria-label="Fork from here"
                      onclick={() => action('fork', { id: m.id })}
                    >
                      <GitFork />
                    </button>
                    {#if account.linked && !mine && i === chat.messages.length - 1}<button
                        title="Regenerate"
                        aria-label="Regenerate"
                        disabled={!!chat.run}
                        onclick={() => action('retry', { id: m.id })}
                      >
                        <RefreshCw />
                      </button>{/if}
                  </div>{/if}
              {/if}
            </article>
          {/each}
          {#if chat.kind === 'compact'}<div class="status">
              <LoaderCircle class="spin" />Compacting context…
            </div>{:else if chat.compacted}<div class="status"><Check />Context compacted</div>{/if}
          {#if chat.error}<div role="alert">{chat.error}</div>{/if}
        </section>
      </div>
    {:else if !account.linked}
      <div class="welcome connect">
        <div class="mark"><Link size={25} /></div>
        <h1>Connect your Codex subscription</h1>
        <p>
          Use your own ChatGPT plan for replies. This private server saves your Codex sign-in until
          you disconnect.
        </p>
        <button class="primary" onclick={() => panel.open()}>
          Connect Codex <ArrowRight size={17} />
        </button>
        <small>Signed in as {account.email}</small>
      </div>
    {:else}
      <div class="welcome">
        <div class="mark"><Layers size={32} /></div>
        <h1>What’s on your mind?</h1>
      </div>
    {/if}
    <footer>
      {#if !stick && chat}<button class="down" aria-label="Scroll to bottom" onclick={bottom}>
          <ArrowDown />
        </button>{/if}
      {#if err}<div class="error" role="alert">
          {err}<button class="right" aria-label="Dismiss" onclick={() => (err = '')}><X /></button>
        </div>{/if}
      {#if !account.linked}
        {#if chat}<button class="primary disconnected" onclick={() => panel.open()}>
            Connect Codex to reply <ArrowRight />
          </button>{/if}
      {:else}
        {#if chat?.pending.length}
          <div class="queue">
            {#each chat.pending as m}<div class="row">
                <CornerDownRight /><span>{m.text || m.files[0]?.name}</span><button
                  class="right"
                  aria-label="Remove pending message"
                  onclick={() => action('unqueue', { id: m.id })}
                >
                  <X />
                </button>
              </div>{/each}
            {#if !chat.run}<button onclick={() => action('resume')}>Resume queue</button>{/if}
          </div>
        {/if}
        <div class="composer" onpaste={paste}>
          {#if files.length}<div class="files">
              {#each files as f}
                <div class="file">
                  {#if f.preview}<img alt="" src={f.preview} />{:else}<FileText />{/if}
                  <div>
                    <span>{f.name}</span>
                    {#if f.error}<small class="danger">{f.error}</small>{:else if f.id}<small>
                        Ready
                      </small>{:else}
                      <small>
                        {f.progress === null
                          ? 'Uploading'
                          : f.progress === 100
                            ? 'Processing…'
                            : f.progress + '%'}
                      </small>
                      <progress
                        aria-label={'Uploading ' + f.name}
                        max="100"
                        value={f.progress ?? undefined}
                      ></progress>{/if}
                  </div>
                  <button aria-label="Remove file" onclick={() => remove(f)}><X /></button>
                </div>
              {/each}
            </div>{/if}
          <Textarea
            id="prompt"
            ariaLabel="Message"
            placeholder={chat?.run ? 'Queue a message…' : 'Message Codex…'}
            bind:value={input}
            onKeydown={keydown}
            onInput={(e) => sessionStorage.setItem(draft(key()), e.target.value)}
            className="prompt"
            maxSize={200}
            disabled={saving || switching}
          />
          <div class="row">
            <input
              hidden
              multiple
              type="file"
              bind:this={picker}
              onchange={() => {
                add(picker.files);
                picker.value = '';
              }}
            />
            <button
              class="circle"
              title="Attach files"
              aria-label="Attach files"
              disabled={saving || switching}
              onclick={() => picker.click()}
            >
              <Plus size={21} />
            </button>
            <div class="right row">
              {#if chat?.run}<button
                  class="circle"
                  aria-label="Stop"
                  onclick={() => action('stop', { id: chat.run })}
                >
                  <Square size={14} fill="currentColor" />
                </button>{/if}
              <button
                aria-label={chat?.run ? 'Queue message' : 'Send'}
                class="circle send"
                disabled={!valid}
                onclick={send}
              >
                <ArrowUp size={20} />
              </button>
            </div>
          </div>
        </div>
        <div class="caption">
          {chat?.run
            ? 'You can switch chats while this finishes.'
            : 'Codex can make mistakes. Check important information.'}
        </div>
      {/if}
    </footer>
  </main>
  {#if preview}<button class="preview" aria-label="Close preview" onclick={() => (preview = '')}>
      <img src={preview} alt="Full size attachment" /><X />
    </button>{/if}
{/if}
