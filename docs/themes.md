# Themes, fonts and custom CSS

Settings, Appearance (UI-04).

## Themes

Dark and light are built in. A theme is a name, a base (dark or light) and colors that replace some of the base's. The choice applies at once in every open tab and on every device you are signed in on.

"Import SillyTavern theme" adds a SillyTavern theme file as a new theme and switches to it. What carries over is in [interop.md](interop.md#themes).

| Settings key (user scope) | Value |
| --- | --- |
| `ui.theme` | `dark`, `light` or the key of a theme |
| `theme.<id>` | `{name, base, colors: {bg: "#112233", ...}, st?}`; colors must be `#rrggbb` |
| `ui.custom_css` | text |

`POST /api/themes/import {op_id, theme, name?}` answers `{key, name, used, ignored}`, the last two being fields of the file.

## Dialogue colors

Off by default (UI-05). Settings, Appearance turns them on for your account. Each character's spoken lines then take the main color of their picture. The character's editor can set another color or keep the theme's. Your own messages always use the theme's.

A color below WCAG AA contrast on the current theme is shown lighter or darker, with the same hue. The saved color does not change.

| Settings key (user scope) | Value |
| --- | --- |
| `ui.dialogue_colors` | `true` when on |
| `dialogue.color.<character id>` | `#rrggbb`, or `theme`; from the picture when not set |

## Fonts and sizes

Chat text, the interface and code each have a font and a size. They are saved on the device, because a phone and a desktop want different sizes and have different fonts installed. Fonts are not downloaded: name one the device has.

## Custom CSS

Added after every other style. Prefer the variables at the top of `web/src/app.css`; class names can change between versions.

```css
:root { --accent: #2dd4bf; --radius: 4px; }
```

It cannot load anything from another site; the page's content security policy blocks that. [Safe mode](safe-mode.md) turns it off, and `?css=off` in the address turns it off for one page.

## For developers

Every color, font, text size and radius in a component comes from a variable in `web/src/app.css`. `web/src/lib/theme/tokens.test.ts` fails on a literal one, on a variable that does not exist, and on a built-in theme whose text falls below WCAG AA (4.5 to 1) on any surface. Text boxes take their border from `--field-border`, which is mixed from `--muted` so that it stays at 3 to 1 or better in the built-in themes and follows an imported one. Do not fade a message, a row that is off or its name with `opacity`: muted text and dialogue colors have no contrast to spare. Give the name `--muted` instead. A new color variable is set in both built-in themes and added to `COLORS` in `web/src/lib/theme/themes.ts`. A message row sets `--dialogue` to its speaker's color; quoted speech falls back to `--quote`. A literal that must stay (a QR code) gets `theme-ignore: reason` in a comment on its line.
