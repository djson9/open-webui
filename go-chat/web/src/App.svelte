<script>
  import { onMount, tick } from 'svelte';
  import {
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
  import Textarea from './Textarea.svelte';
  import Markdown from './Markdown.svelte';

  let configured = true,
    loading = true,
    owner = '',
    history = [],
    chat = null,
    menu = '',
    archive = false,
    query = '',
    models = [],
    model = localStorage.model || '',
    theme = localStorage.theme || 'system';
  let input = '',
    files = [],
    switching = false,
    saving = false,
    err = '',
    copied = '',
    editing = '',
    edit = '',
    preview = '',
    drag = false;
  let small = matchMedia('(max-width:760px)').matches,
    sidebar = !small,
    scrollbox,
    picker,
    search,
    stick = true,
    events,
    nav = 0,
    uploads = {};
  let key = () => chat?.id || 'new';
  let draft = (k) => 'draft:' + owner + ':' + k;
  let icons = { system: Monitor, light: Sun, dark: Moon };
  $: document.documentElement.dataset.theme = theme;
  $: document.title = chat?.title ? chat.title + ' · Go Chat' : 'Go Chat';
  $: valid = !!(input.trim() || files.length) && files.every((f) => f.id) && !saving && !switching;
  $: visible = history.filter(
    (h) => h.archived === archive && h.title.toLowerCase().includes(query.toLowerCase())
  );
  $: groups = ['Pinned', 'Today', 'Yesterday', 'Previous 7 days', 'Earlier']
    .map((label) => ({ label, rows: visible.filter((h) => group(h) === label) }))
    .filter((g) => g.rows.length);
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
  async function api(path, data) {
    const r = await fetch(
      '/api/' + path,
      data
        ? {
            method: 'POST',
            headers: { 'content-type': 'application/json' },
            body: JSON.stringify(data)
          }
        : {}
    );
    if (r.status === 401) {
      owner = '';
      throw Error('Sign in to continue.');
    }
    if (!r.ok) throw Error((await r.text()).slice(0, 350));
    return r.status === 204 ? null : r.json();
  }
  async function refresh() {
    history = await api('chats');
  }
  async function init() {
    try {
      owner = (await api('me')).owner;
      api('models')
        .then((ms) => {
          models = ms;
          if (!ms.includes(model)) model = ms[0] || '';
        })
        .catch(fail);
      await Promise.all([refresh(), navigate(location.pathname.split('/')[2] || '', false)]);
    } catch (e) {
      if (owner) fail(e);
      else configured = (await (await fetch('/auth/status')).json()).configured;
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
    input = localStorage.getItem(draft(k || 'new')) || '';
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
    localStorage.removeItem(draft(k));
    const ok = await action('send', { text, model, files: batch.map((f) => f.id) }, k);
    if (!ok) {
      uploads[k] = batch;
      localStorage.setItem(draft(k), text);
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
    const k = key();
    for (let file of Array.from(list)) {
      if (saving) return;
      if (files.length >= 5) {
        err = 'Up to five files per message.';
        break;
      }
      const xhr = new XMLHttpRequest();
      const row = {
        name: file.name,
        progress: null,
        xhr,
        preview: /^image\/(png|jpeg|webp)$/.test(file.type) ? URL.createObjectURL(file) : null
      };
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
    if (e.key === 'Escape') {
      preview = '';
      editing = '';
      menu = '';
      if (small) sidebar = false;
    }
    if (!owner || !(e.metaKey || e.ctrlKey)) return;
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
    const timer = setInterval(() => {
      if (owner && history.some((h) => h.run && h.id !== key())) refresh().catch(fail);
    }, 4000);
    return () => {
      events?.close();
      clearInterval(timer);
    };
  });
</script>

<svelte:window
  on:popstate={() => navigate(location.pathname.split('/')[2] || '', false)}
  on:keydown={shortcuts}
  on:click={() => (menu = '')}
  on:resize={() => {
    const now = innerWidth <= 760;
    if (now !== small) {
      small = now;
      sidebar = !small;
    }
  }}
/>
{#if loading}<div class="login"><LoaderCircle class="spin" /></div>
{:else if !owner}
  <div class="login">
    <span class="brand"><Layers size={26} /></span>
    <h1>Go Chat</h1>
    {#if configured}<p>Sign in to your private workspace.</p>
      <a href="/auth/login" class="primary">
        Continue with Google <ArrowRight size={17} />
      </a>{:else}<p>Google sign-in is waiting for server setup.</p>
      <button class="primary" on:click={() => location.reload()}>
        Check again <RefreshCw />
      </button>{/if}
  </div>
{:else}
  {#if sidebar}
    {#if small}<button
        class="backdrop"
        aria-label="Dismiss sidebar"
        on:click={() => (sidebar = false)}
      ></button>{/if}
    <aside>
      <div class="row head">
        <b class="brand"><Layers size={19} /></b><strong>Go Chat</strong><button
          class="right"
          aria-label="Close sidebar"
          on:click={() => (sidebar = false)}
        >
          <PanelLeft />
        </button>
      </div>
      <button class="new" aria-label="New chat" on:click={() => navigate()}>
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
      {#if archive}<button class="nav" on:click={() => (archive = false)}>← All chats</button>{/if}
      <div class="list">
        {#each groups as g}
          <h4>{g.label === 'Pinned' ? 'Pinned' : g.label}</h4>
          {#each g.rows as h (h.id)}
            <div class="entry" class:active={h.id === chat?.id}>
              <button class="title" on:click={() => navigate(h.id)}>
                {#if h.run}<LoaderCircle class="spin" size={14} />{/if}<span>{h.title}</span>
              </button>
              <button
                class="more"
                aria-label={'Actions for ' + h.title}
                on:click|stopPropagation={() => (menu = menu === h.id ? '' : h.id)}
              >
                <Ellipsis />
              </button>
              {#if menu === h.id}
                <div class="popup">
                  <button on:click={() => action('pin', {}, h.id)}>
                    {#if h.pinned}<PinOff />Unpin{:else}<Pin />Pin{/if}
                  </button>
                  <button on:click={() => rename(h)}><Pencil />Rename</button>
                  <button on:click={() => action('archive', {}, h.id)}>
                    {#if archive}<ArchiveRestore />Restore{:else}<Archive />Archive{/if}
                  </button>
                  <button
                    class="danger"
                    on:click={() =>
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
        class="nav"
        class:active={archive}
        on:click={() => {
          archive = !archive;
          query = '';
        }}
      >
        <Archive />Archived chats
      </button>
      <div class="row account">
        <b>{owner[0].toUpperCase()}</b><span>{owner.split('@')[0]}</span><button
          class="right"
          title={'Theme · ' + theme}
          aria-label="Change theme"
          on:click={() =>
            (localStorage.theme = theme =
              theme === 'system' ? 'light' : theme === 'light' ? 'dark' : 'system')}
        >
          <svelte:component this={icons[theme]} />
        </button><button
          aria-label="Sign out"
          on:click={async () => {
            await api('logout', {});
            location.assign('/');
          }}
        >
          <LogOut />
        </button>
      </div>
    </aside>
  {/if}
  <main
    class:empty={!chat}
    class:drag
    on:dragover|preventDefault={() => (drag = true)}
    on:dragleave={() => (drag = false)}
    on:drop|preventDefault={(e) => {
      drag = false;
      add(e.dataTransfer.files);
    }}
  >
    <header>
      {#if !sidebar}<button aria-label="Open sidebar" on:click={() => (sidebar = true)}>
          <PanelLeft />
        </button>{/if}
      <label class="model">
        <select
          aria-label="Model"
          bind:value={model}
          on:change={(e) => (localStorage.model = e.target.value)}
        >
          {#if !models.length}<option value={model}>
              {model || 'Codex'}
            </option>{/if}{#each models as m}<option value={m}>{m}</option>{/each}
        </select><ChevronDown size={15} />
      </label>
      <div class="right row">
        {#if chat}<button
            disabled={!!chat.run}
            aria-label="Compact context"
            title="Compact context"
            on:click={() => action('compact')}
          >
            <Layers />{#if !small}Compact{/if}
          </button>{/if}<button
          title="New chat"
          aria-label="Start new conversation"
          on:click={() => navigate()}
        >
          <SquarePen />
        </button>
      </div>
    </header>
    {#if chat}
      <div
        class="transcript"
        bind:this={scrollbox}
        on:scroll={() =>
          (stick = scrollbox.scrollHeight - scrollbox.scrollTop - scrollbox.clientHeight < 90)}
      >
        <section>
          {#each chat.messages as m, i (m.id)}
            {@const mine = m.role === 'user'}
            {@const live = chat.kind === 'reply' && i === chat.messages.length - 1}
            <article class:mine>
              {#if !mine}<div class="byline">
                  <b class="brand"><Layers size={14} /></b>{m.model || 'Codex'}
                </div>{/if}
              {#if m.files?.length}<div class="files">
                  {#each m.files as f}
                    {#if f.mime.startsWith('image/')}<button
                        on:click={() => (preview = '/api/files/' + f.id)}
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
                    <button class="right" on:click={() => (editing = '')}>Cancel</button><button
                      class="primary"
                      disabled={!edit.trim()}
                      on:click={() => saveEdit(m)}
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
                    <button title="Copy" aria-label="Copy message" on:click={() => copy(m)}>
                      {#if copied === m.id}<Check />{:else}<Copy />{/if}
                    </button>
                    <button
                      title="Edit"
                      aria-label={mine ? 'Edit prompt' : 'Edit response'}
                      disabled={!!chat.run}
                      on:click={() => {
                        editing = m.id;
                        edit = m.text;
                      }}
                    >
                      <Pencil />
                    </button>
                    <button
                      title="Fork from here"
                      aria-label="Fork from here"
                      on:click={() => action('fork', { id: m.id })}
                    >
                      <GitFork />
                    </button>
                    {#if !mine && i === chat.messages.length - 1}<button
                        title="Regenerate"
                        aria-label="Regenerate"
                        disabled={!!chat.run}
                        on:click={() => action('retry', { id: m.id })}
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
    {:else}
      <div class="welcome">
        <div class="mark"><Layers size={32} /></div>
        <h1>What’s on your mind?</h1>
      </div>
    {/if}
    <footer>
      {#if !stick && chat}<button class="down" aria-label="Scroll to bottom" on:click={bottom}>
          <ArrowDown />
        </button>{/if}
      {#if err}<div class="error" role="alert">
          {err}<button class="right" aria-label="Dismiss" on:click={() => (err = '')}><X /></button>
        </div>{/if}
      {#if chat?.pending.length}
        <div class="queue">
          {#each chat.pending as m}<div class="row">
              <CornerDownRight /><span>{m.text || m.files[0]?.name}</span><button
                class="right"
                aria-label="Remove pending message"
                on:click={() => action('unqueue', { id: m.id })}
              >
                <X />
              </button>
            </div>{/each}
          {#if !chat.run}<button on:click={() => action('resume')}>Resume queue</button>{/if}
        </div>
      {/if}
      <div class="composer" on:paste={paste}>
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
                    <progress max="100" value={f.progress ?? undefined}></progress>{/if}
                </div>
                <button aria-label="Remove file" on:click={() => remove(f)}><X /></button>
              </div>
            {/each}
          </div>{/if}
        <Textarea
          id="prompt"
          ariaLabel="Message"
          placeholder={chat?.run ? 'Queue a message…' : 'Message Codex…'}
          bind:value={input}
          onKeydown={keydown}
          onInput={(e) => localStorage.setItem(draft(key()), e.target.value)}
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
            on:change={() => {
              add(picker.files);
              picker.value = '';
            }}
          />
          <button
            class="circle"
            title="Attach files"
            aria-label="Attach files"
            disabled={saving || switching}
            on:click={() => picker.click()}
          >
            <Plus size={21} />
          </button>
          <div class="right row">
            {#if chat?.run}<button
                class="circle"
                aria-label="Stop"
                on:click={() => action('stop', { id: chat.run })}
              >
                <Square size={14} fill="currentColor" />
              </button>{/if}
            <button
              aria-label={chat?.run ? 'Queue message' : 'Send'}
              class="circle send"
              disabled={!valid}
              on:click={send}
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
    </footer>
  </main>
  {#if preview}<button class="preview" aria-label="Close preview" on:click={() => (preview = '')}>
      <img src={preview} alt="Full size attachment" /><X />
    </button>{/if}
{/if}
