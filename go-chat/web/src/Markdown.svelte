<script>
  import { marked } from 'marked';
  import DOMPurify from 'dompurify';
  import hljs from 'highlight.js/lib/common';
  let { text } = $props();
  let root = $state();
  function render(source) {
    const fragment = DOMPurify.sanitize(marked.parse(source), {
      RETURN_DOM_FRAGMENT: true,
      ALLOWED_TAGS: [
        'p',
        'ul',
        'li',
        'ol',
        'pre',
        'code',
        'strong',
        'em',
        'del',
        'h1',
        'h2',
        'h3',
        'h4',
        'h5',
        'h6',
        'table',
        'thead',
        'tbody',
        'th',
        'td',
        'tr',
        'br',
        'a',
        'blockquote',
        'hr'
      ],
      ALLOWED_ATTR: ['href', 'class']
    });
    for (const a of fragment.querySelectorAll('a')) {
      if (!/^https?:\/\//i.test(a.getAttribute('href') || '')) a.removeAttribute('href');
      a.rel = 'noopener noreferrer';
      a.target = '_blank';
    }
    for (const code of fragment.querySelectorAll('pre code')) {
      let lang = code.className.replace('language-', '');
      if (hljs.getLanguage(lang))
        code.innerHTML = hljs.highlight(code.textContent, { language: lang }).value;
      const b = document.createElement('button');
      b.textContent = 'Copy code';
      b.className = 'copycode';
      b.onclick = async () => {
        await navigator.clipboard.writeText(code.textContent);
        b.textContent = 'Copied';
        setTimeout(() => (b.textContent = 'Copy code'), 1400);
      };
      code.before(b);
    }
    return fragment;
  }
  $effect(() => {
    if (root) root.replaceChildren(render(text));
  });
</script>

<div class="markdown" bind:this={root}></div>
