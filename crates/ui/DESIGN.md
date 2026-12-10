# folio-ui: design system rules

Source of truth for the look: the validated mockup, saved as `mockup/Main.dc.html`
(open it in a browser, or read its inline styles) and the tokens in `src/tokens.rs`.

## Rules

1. **Tokens only.** No literal colours, font names, pixel sizes, radii or spacing in
   components. Read `folio_ui::tokens(cx)`. If a value is missing, do not invent a
   literal: use the nearest token and list the gap in your report.
2. **Component shape.** A builder struct with `#[derive(IntoElement)]` and
   `impl RenderOnce`. `new(...)` takes what is required; optional things are chained
   builder methods. Stateless: selection, hover-independent state and text come in as
   data; clicks go out through `on_click(impl Fn(&ClickEvent, &mut Window, &mut App) + 'static)`.
   Only use an `Entity` + `Render` when the component truly owns state.
3. **No dependencies** on folio-core, folio-store or folio-app. Plain data in.
4. **Reuse.** Modules may use `crate::primitives`, `crate::interact` and `crate::motion`.
   Never keep a private copy of a primitive: extend the primitive instead.
5. **Icons**: `Icon::new(IconName::X).size(t.icon_md).color(...)`. Never emoji or glyphs.
6. **Both themes.** Everything must read well in dark and light, and with any of the
   four accents. Text contrast at least 4.5:1.
7. **Interaction states.** Hover, pressed (active), selected, disabled, and a visible
   keyboard focus ring where the element is focusable. Cursor pointer on clickables.
8. **Text** in the gallery is Spanish (the app's first language); code, comments and
   doc comments in English. Every public item gets a one-line doc comment.
9. **Gallery.** Your module exposes `pub fn gallery(window: &mut Window, cx: &mut App) -> AnyElement`
   showing every component in every variant and state, labelled, grouped in rows.
10. **Tests** for any pure logic (layout maths, date grids, truncation). No tests for looks.

## Build and view

All modules are always built together (they share `primitives`, `interact` and `motion`);
there are no cargo features.

    ./x.ps1 build -p folio-ui --examples
    target\debug\examples\gallery.exe   # every component; T dark/light, F serif/sans, A accent, M reduce motion
    target\debug\examples\shell.exe     # the full window assembled from crate components (same keys)

Run from PowerShell in the repo root. Env: `FOLIO_GALLERY_W`, `FOLIO_GALLERY_H`,
`FOLIO_GALLERY_LIGHT=1` (gallery); `FOLIO_SHELL_W`, `FOLIO_SHELL_H`, `FOLIO_SHELL_LIGHT=1` (shell).

## Shared building blocks

- `interact::interactive`: the single place for hover, pressed, focus ring and disabled.
- `motion`: animation helpers and `Presence` (exit animations). Read its module doc for what
  GPUI can and cannot animate. Durations/easings are tokens (`motion_*`, `ease_*`); the
  `reduce_motion` token collapses everything. Hover fills cannot be transitioned in GPUI.
- `folio_ui::prelude::*` re-exports the common components.
