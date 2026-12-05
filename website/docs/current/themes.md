---
title: Themes
description: Every Ghostty and Rex theme, your own terminal's theme, or custom colors.
---
<!-- fixme: placeholder copy -->

The theme decides the colors programs' ANSI colors map to, the background and foreground, and the cursor, which matters for screenshots and for asserting colors with `styles()`.

## By name

```js
launch("htop", { theme: "Dracula" });
launch("htop", { theme: "catppuccin mocha" });
launch("htop", { theme: "Merino Dark" });
```

testingterm bundles all of Ghostty's themes (over 600) and Rex's built-in themes, plus its own `dark` (default) and `light`. Names ignore case and spaces; a typo gets suggestions. List them with `testingterm themes`, or `testingterm themes nord` to filter. In TypeScript the names autocomplete.

Prefix `ghostty:` or `rex:` to pick from one collection when names collide, for example `rex:merino-dark`.

## Your own terminal's theme

```js
launch("htop", { theme: "ghostty" });
launch("htop", { theme: "rex:light" });
```

- `"ghostty"` reads your Ghostty config: the usual config files, every `config-file` include, theme files in your `themes` folders, `background` / `foreground` / `palette` overrides, and `font-size`. A `light:X,dark:Y` theme follows the system appearance; add `:light` or `:dark` to choose.
- `"rex"` uses the theme Rex is set to for the current appearance (macOS).

Screenshots then look like the user's own terminal.

## Custom colors

```js
launch("htop", {
  theme: {
    base: "Nord",
    background: "#000000",
    cursor: "#88c0d0",
    palette: { 1: "#ff5555", 208: "#ff8700" },
  },
});
```

`palette` is an array for colors 0, 1, 2, ... or an object for any of the 256. Anything left out comes from `base` (default `dark`).

## Switching while running

```js
await term.setTheme("Tokyo Night");
await term.setTheme({ base: "Dracula", background: "#101010" });
```

Programs that follow the terminal's dark or light mode see the switch the same way they would in Ghostty when the OS appearance changes. A program that turned on mode 2031 gets `CSI ? 997 ; 1 n` (dark) or `CSI ? 997 ; 2 n` (light) when the switch changes the side, and `CSI ? 996 n` is always answered with the current one. A theme counts as dark when its background is darker than its foreground, so custom colors work too.

From the CLI: `testingterm theme "Gruvbox Dark"`, or `testingterm theme --base Nord --background "#000000"`. For a whole run: `testingterm run --theme light` or `TESTINGTERM_THEME=light`.
