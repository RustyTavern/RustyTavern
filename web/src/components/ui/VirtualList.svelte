<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!--
  A virtualized list for chats (ARCHITECTURE.md 2.1: virtualize from day one).
  Rows have any height; each is measured once drawn and estimated before.
  Contract for row renderers: a row may change height at any time (streaming,
  images, a reasoning block opening); the list keeps the row the user is
  reading in place, or stays at the bottom if the user was at the bottom.
  Only rows near the viewport exist in the DOM.
-->
<script lang="ts" generics="T">
  import { tick, type Snippet } from 'svelte';
  import { SvelteMap } from 'svelte/reactivity';

  interface Props {
    items: T[];
    key: (item: T) => string | number;
    row: Snippet<[T, number]>;
    footer?: Snippet;
    estimate?: number;
    /** Extra pixels drawn above and below the viewport. */
    overscan?: number;
    active?: boolean;
    atBottom?: boolean;
    onneartop?: () => void;
    /** Called with the drawn index range whenever it changes, so a caller can prefetch what is just outside it. */
    onrange?: (start: number, end: number) => void;
    /** Chats open at the newest message; other lists open at the top. */
    bottom?: boolean;
  }

  let {
    items,
    key,
    row,
    footer,
    estimate = 120,
    overscan = 800,
    active = true,
    atBottom = $bindable(true),
    onneartop,
    onrange,
    bottom = true,
  }: Props = $props();

  let el: HTMLDivElement | undefined = $state();
  let scrollTop = $state(0);
  let viewH = $state(0);
  let footH = $state(0);
  const heights = new SvelteMap<string | number, number>();

  // The row the user is reading and how far into it, so layout changes
  // above it never move it.
  let anchorKey: string | number | undefined;
  let anchorDelta = 0;
  // svelte-ignore state_referenced_locally
  let stick = bottom;
  /** Where this list last scrolled itself; a scroll event landing there is ours, not the reader's. */
  let ownTop = -1;
  /**
   * The last long move by this list, made for a page of older messages. The
   * Servo window can add a wheel turn that was already on its way to the
   * position from before it, which takes the whole move back (#1192).
   */
  let moved = { by: 0, at: 0 };
  const LONG_MOVE = 3000;
  const MOVE_MS = 500;
  /**
   * How far above the viewport to ask for more once the reader has left the
   * bottom. About 40 notches of a wheel: a request can take as long as a whole
   * fast scroll, and what the reader turns after reaching the top is lost.
   */
  const AHEAD = 6000;

  const keys = $derived(items.map(key));
  const offsets = $derived.by(() => {
    const o = new Array<number>(items.length + 1);
    o[0] = 0;
    for (let i = 0; i < items.length; i++) o[i + 1] = o[i]! + (heights.get(keys[i]!) ?? estimate);
    return o;
  });
  const total = $derived((offsets[items.length] ?? 0) + footH);

  function firstAfter(y: number, o = offsets): number {
    let lo = 0;
    let hi = o.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (o[mid + 1]! > y) hi = mid;
      else lo = mid + 1;
    }
    return lo;
  }

  /** The rows as they were last laid out: what a scroll position the reader chose refers to. */
  let laid: { keys: (string | number)[]; offsets: number[] } = { keys: [], offsets: [0] };

  const range = $derived.by(() => {
    const start = firstAfter(Math.max(0, scrollTop - overscan));
    const end = Math.min(items.length, firstAfter(scrollTop + viewH + overscan) + 1);
    return [start, end] as const;
  });

  $effect(() => {
    onrange?.(range[0], range[1]);
  });

  function scrolled() {
    if (!el || !active || el.clientHeight === 0) return;
    redo(el);
    remember(el);
    if (el.scrollTop < (stick ? 600 : AHEAD)) onneartop?.();
  }

  /** Makes a long move again when the window took it back, and keeps the turn that did it. */
  function redo(el: HTMLDivElement) {
    if (!moved.by || performance.now() - moved.at > MOVE_MS) return;
    const turned = el.scrollTop - scrollTop;
    if (Math.abs(turned + moved.by) >= Math.abs(turned)) return;
    el.scrollTop += moved.by;
    // Once only: a reader who jumps to the top looks the same and must get there.
    moved.by = 0;
  }

  function remember(el: HTMLDivElement) {
    scrollTop = el.scrollTop;
    viewH = el.clientHeight;
    // Rows measured after our own scroll can grow the list before its scroll
    // event arrives; that must not count as the reader leaving the bottom.
    const near = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
    if (near || Math.abs(el.scrollTop - ownTop) > 1) {
      stick = near;
      atBottom = near;
    }
    const i = firstAfter(el.scrollTop, laid.offsets);
    const k = laid.keys[i];
    if (k !== undefined) {
      anchorKey = k;
      anchorDelta = el.scrollTop - laid.offsets[i]!;
    }
  }

  function restore() {
    if (!el || !active || el.clientHeight === 0) return;
    redo(el);
    // The reader may have scrolled before their scroll event reached us; a
    // restore from the old anchor (or back to the bottom) would undo that.
    // They scrolled over the rows as they were before this change.
    if (Math.abs(el.scrollTop - scrollTop) > 1 && Math.abs(el.scrollTop - ownTop) > 1) remember(el);
    laid = { keys, offsets };
    if (stick) {
      el.scrollTop = el.scrollHeight;
      ownTop = el.scrollTop;
    } else if (anchorKey !== undefined) {
      const i = items.findIndex((x) => key(x) === anchorKey);
      if (i >= 0) {
        const y = offsets[i]! + anchorDelta;
        if (Math.abs(el.scrollTop - y) > 1) {
          const from = el.scrollTop;
          el.scrollTop = y;
          ownTop = el.scrollTop;
          if (ownTop - from > LONG_MOVE) moved = { by: ownTop - from, at: performance.now() };
        }
      }
    }
    scrollTop = el.scrollTop;
  }

  // After any change of size or content, put the reader back where they were.
  $effect(() => {
    void total;
    void items.length;
    void tick().then(restore);
  });

  // A tab that was hidden lost its scroll position with its layout box.
  $effect(() => {
    if (active) void tick().then(() => {
      if (el) viewH = el.clientHeight;
      restore();
    });
  });

  let ro: ResizeObserver | undefined;
  const watched = new Map<Element, string | number>();

  function measure(k: string | number) {
    return (node: HTMLElement) => {
      ro ??= new ResizeObserver((entries) => {
        for (const e of entries) {
          const kk = watched.get(e.target);
          const h = (e.target as HTMLElement).offsetHeight;
          // Zero means hidden (tab in the background), not a real size.
          if (kk !== undefined && h > 0 && heights.get(kk) !== h) heights.set(kk, h);
        }
      });
      watched.set(node, k);
      ro.observe(node);
      return () => {
        watched.delete(node);
        ro?.unobserve(node);
      };
    };
  }

  function watchFoot(node: HTMLElement) {
    const r = new ResizeObserver(() => {
      if (node.offsetHeight > 0 || active) footH = node.offsetHeight;
    });
    r.observe(node);
    return () => r.disconnect();
  }

  function watchView(node: HTMLElement) {
    const r = new ResizeObserver(() => {
      if (node.clientHeight > 0) {
        viewH = node.clientHeight;
        restore();
      }
    });
    r.observe(node);
    return () => r.disconnect();
  }

  /** Brings a row into view near the top and keeps it there while rows around it are measured. False if it is not in the list. */
  export function scrollToKey(k: string | number): boolean {
    const i = items.findIndex((x) => key(x) === k);
    if (i < 0 || !el) return false;
    stick = false;
    atBottom = false;
    anchorKey = k;
    anchorDelta = -48;
    moved.by = 0;
    el.scrollTop = Math.max(0, offsets[i]! - 48);
    ownTop = el.scrollTop;
    scrollTop = el.scrollTop;
    return true;
  }

  export function scrollToBottom() {
    stick = true;
    atBottom = true;
    moved.by = 0;
    if (el) {
      el.scrollTop = el.scrollHeight;
      ownTop = el.scrollTop;
    }
  }
</script>

<div class="vl" bind:this={el} onscroll={scrolled} {@attach watchView}>
  <div class="space" style:height="{total}px">
    {#each items.slice(range[0], range[1]) as it, j (key(it))}
      <div class="vrow" style:transform="translateY({offsets[range[0] + j]}px)" {@attach measure(key(it))}>
        {@render row(it, range[0] + j)}
      </div>
    {/each}
    {#if footer}
      <div class="foot" style:transform="translateY({offsets[items.length]}px)" {@attach watchFoot}>
        {@render footer()}
      </div>
    {/if}
  </div>
</div>

<style>
  .vl { height: 100%; overflow-y: auto; overflow-anchor: none; overscroll-behavior: contain; contain: strict; }
  .space { position: relative; width: 100%; }
  .vrow, .foot { position: absolute; top: 0; left: 0; right: 0; contain: layout style; }
</style>
