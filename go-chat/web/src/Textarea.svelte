<script lang="ts">
  import { onMount } from 'svelte';
  import type { HTMLTextareaAttributes } from 'svelte/elements';

  interface Props {
    value?: string;
    placeholder?: string;
    rows?: number;
    minSize?: number | null;
    maxSize?: number | null;
    required?: boolean;
    readonly?: boolean;
    disabled?: boolean;
    id?: string | undefined;
    autocomplete?: HTMLTextareaAttributes['autocomplete'];
    spellcheck?: boolean | undefined;
    autocapitalize?: HTMLTextareaAttributes['autocapitalize'];
    onKeydown?: (event: KeyboardEvent) => void;
    className?: string;
    ariaLabel?: string | null;
    onInput?: (event: Event) => void;
    onBlur?: (event: FocusEvent) => void;
  }

  let {
    value = $bindable(''),
    placeholder = '',
    rows = 1,
    minSize = null,
    maxSize = null,
    required = false,
    readonly = false,
    disabled = false,
    id = undefined,
    autocomplete = undefined,
    spellcheck = undefined,
    autocapitalize = undefined,
    onKeydown = () => {},
    className = 'w-full rounded-lg px-3.5 py-2 text-sm bg-base-50 dark:text-base-300 dark:bg-base-850 outline-hidden  h-full',
    ariaLabel = null,
    onInput = () => {},
    onBlur = () => {}
  }: Props = $props();

  let textareaElement: HTMLTextAreaElement | null = $state(null);

  // The bound element exists on mount. Cancel the layout callback on navigation.
  onMount(() => {
    resize();
    const frame = requestAnimationFrame(resize);
    return () => cancelAnimationFrame(frame);
  });

  const resize = () => {
    if (textareaElement) {
      // Remember scrolled ancestors before resizing; typing should not rearrange the scenery.
      const activeScrollParents: { el: HTMLElement; top: number }[] = [];
      let p = textareaElement.parentNode;
      while (p && p !== document.body) {
        if (p instanceof HTMLElement && p.scrollTop > 0) {
          activeScrollParents.push({ el: p, top: p.scrollTop });
        }
        p = p.parentNode;
      }
      const windowScrollY = window.scrollY;

      textareaElement.style.height = '';

      // A hidden textarea (e.g. in a background tab) measures 0; leave sizing to field-sizing.
      let height = textareaElement.scrollHeight;
      if (height === 0) return;
      if (maxSize && height > maxSize) {
        height = maxSize;
      }
      if (minSize && height < minSize) {
        height = minSize;
      }

      textareaElement.style.height = `${height}px`;

      // Restore only changed offsets; the rest of the page can stay seated.
      activeScrollParents.forEach((p) => {
        if (p.el.scrollTop !== p.top) p.el.scrollTop = p.top;
      });
      if (window.scrollY !== windowScrollY) {
        window.scrollTo(window.scrollX, windowScrollY);
      }
    }
  };
</script>

<textarea
  bind:this={textareaElement}
  bind:value
  {placeholder}
  aria-label={ariaLabel}
  class={className}
  style="field-sizing: content;{maxSize ? ` max-height: ${maxSize}px;` : ''}"
  {rows}
  {required}
  {readonly}
  {disabled}
  {id}
  {autocomplete}
  {spellcheck}
  {autocapitalize}
  onkeydown={onKeydown}
  oninput={(e) => {
    resize();

    onInput(e);
  }}
  onfocus={() => {
    resize();
  }}
  onblur={onBlur}></textarea>
