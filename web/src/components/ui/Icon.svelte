<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- Line icons drawn for RustyTavern, on a 24 unit grid. Decorative: the
     button around an icon carries the name. -->
<script lang="ts" module>
  const dot = (x: number, y: number, r: number) => `M${x - r} ${y}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`;

  const ICONS = {
    edit: 'M4 20h4L19 9l-4-4L4 16v4zM13 7l4 4',
    revise: 'M4 6h12M4 11h7M4 16h5M12 19l1-4 6-6 3 3-6 6z',
    grammar: 'M3 16L8 4l5 12M5 12h6M12 18l3 3 6-7',
    copy: 'M9 9h11v11H9zM5 15V5a1 1 0 0 1 1-1h9',
    lore: 'M5 4h11a3 3 0 0 1 3 3v13H8a3 3 0 0 1-3-3zM5 17a3 3 0 0 1 3-3h11',
    branch: `${dot(6, 5, 2)}${dot(6, 19, 2)}${dot(18, 7, 2)}M6 7v10M18 9c0 5-12 2-12 7`,
    swipes: 'M8 8h12v12H8zM4 16V4h12M11.5 12.5h5M11.5 16h3',
    reroll: 'M20 12a8 8 0 1 1-2.6-5.9M20 3v4.5h-4.5',
    copyChat: 'M4 5h16v11H9l-5 4zM12 8v5M9.5 10.5h5',
    hide: 'M3 3l18 18M10.6 6.2A9.5 9.5 0 0 1 12 6c5 0 8.5 4.5 9.5 6a15 15 0 0 1-3 3.5M6.3 7.6A15 15 0 0 0 2.5 12C3.5 13.5 7 18 12 18c1.4 0 2.7-.4 3.8-.9',
    show: `M2.5 12C3.5 10.5 7 6 12 6s8.5 4.5 9.5 6c-1 1.5-4.5 6-9.5 6S3.5 13.5 2.5 12z${dot(12, 12, 3)}`,
    select: 'M4 4h16v16H4zM8 12l3 3 5-6',
    summary: 'M5 4h14v16H5zM8.5 9h7M8.5 12.5h7M8.5 16h4',
    tracker: 'M4 20V10h4v10zM10 20V4h4v16zM16 20v-7h4v7z',
    trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6',
    characters: `${dot(9, 8, 3)}M3 20a6 6 0 0 1 12 0${dot(17.5, 9, 2.5)}M17 14.5a5 5 0 0 1 4 5.5`,
    search: `${dot(11, 11, 6)}M20 20l-4.5-4.5`,
    settings: `M4 7h10M18 7h2M4 17h2M10 17h10${dot(16, 7, 2)}${dot(8, 17, 2)}`,
    queue: `${dot(12, 12, 8)}M12 8v4l3 2`,
    tags: `M3 12V4h8l9 9-8 8z${dot(7.5, 8.5, 1.2)}`,
    folder: 'M3 6h6l2 2h10v11H3z',
    chats: 'M4 5h16v11H9l-5 4z',
    tabs: 'M3 7h18v12H3zM3 7l2-3h5l2 3',
    grip: `${dot(9, 6, 1)}${dot(15, 6, 1)}${dot(9, 12, 1)}${dot(15, 12, 1)}${dot(9, 18, 1)}${dot(15, 18, 1)}`,
    more: `${dot(5, 12, 1.2)}${dot(12, 12, 1.2)}${dot(19, 12, 1.2)}`,
    up: 'M6 15l6-6 6 6',
    down: 'M6 9l6 6 6-6',
    chevron: 'M9 6l6 6-6 6',
    expand: 'M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5',
    collapse: 'M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5',
    extension: 'M10 5a2 2 0 1 1 4 0v2h5v5h-2a2 2 0 1 0 0 4h2v5H5v-5h2a2 2 0 1 0 0-4H5V7h5z',
    info: `${dot(12, 12, 9)}M12 11v5M12 8v.01`,
    grid: 'M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z',
    gallery: 'M4 4h7v16H4zM13 4h7v16h-7z',
    image: `M4 5h16v14H4z${dot(9, 10, 1.5)}M4 17l5-5 4 4 3-3 4 4`,
  } as const;

  export type IconName = keyof typeof ICONS;
</script>

<script lang="ts">
  let { name, size = 18 }: { name: IconName; size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false" data-icon={name}>
  <path d={ICONS[name]} />
</svg>

<style>
  svg { display: block; flex: none; }
</style>
