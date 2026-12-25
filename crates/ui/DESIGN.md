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
   keyboard focus ring where the element is focusable (drawn inside its edge: an outer shadow is
   painted under the element and fills one without a background). Cursor pointer on clickables.
8. **Text** in the gallery is Spanish (the app's first language); code, comments and
   doc comments in English. Every public item gets a one-line doc comment.
9. **Gallery.** Your module exposes `pub fn gallery(window: &mut Window, cx: &mut App) -> AnyElement`
   showing every component in every variant and state, labelled, grouped in rows.
10. **Tests** for any pure logic (layout maths, date grids, truncation). No tests for looks.

11. **Three sizes.** `Tokens` come in `Density::Compact` (the numbers written in `Tokens::new`), `Normal` (default) and
    `Large`. A fixed `px()` box with text inside is too small in `Large`: use a token, or let the text decide.

## Build and view

All modules are always built together (they share `primitives`, `interact` and `motion`);
there are no cargo features.

    ./x.ps1 build -p folio-ui --examples
    target\debug\examples\gallery.exe   # every component; T dark/light, F serif/sans, A accent, M reduce motion
    target\debug\examples\shell.exe     # the full window assembled from crate components (same keys)

Run from PowerShell in the repo root. Env: `FOLIO_GALLERY_W`, `FOLIO_GALLERY_H`,
`FOLIO_GALLERY_LIGHT=1` (gallery); `FOLIO_SHELL_W`, `FOLIO_SHELL_H`, `FOLIO_SHELL_LIGHT=1` (shell).

## Shared building blocks

- `sidebar_nav`: the primary navigation in its two layouts (`NavLayout::Row`, the default, and `List`; the user
  chooses) and the footer. Only one place is marked at a time: with a note open, the pill fades out.
- `hero`: the landscape of Home.
- `interact`: the single place for hover, pressed, focus ring and disabled. `alive` for controls (animated),
  `interactive` for rows of long or virtualised lists (instant and cheap), `folio_ui::tap(id)` for a hand-made
  control of the app: use it instead of `div().id(id)` and keep writing `.hover(..)` and `.on_click(..)`.
- `motion`: animation helpers and `Presence` (exit animations). Read its module doc for what
  GPUI can and cannot animate. Durations/easings are tokens (`motion_*`, `ease_*`); the
  `reduce_motion` token collapses everything. GPUI's own `.hover(..)` switches at once; `alive` and `tap`
  make it glide.
- `folio_ui::prelude::*` re-exports the common components.

## Movimiento de los controles

Soft, with a light spring; alive but calm. The feel of the sidebar, everywhere.

- **Hover**: in over `motion_hover` (120 ms), out over `motion_leave` (200 ms). **Pressed**: the control sinks
  `press_depth` (1 px) and comes back with a spring. **Selected, disabled**: colours cross-fade, they never switch.
- **One moving mark per group.** Options, menus, the panel rail and the palette have a single highlight that
  slides between them (`interact::glide`), not one that switches off here and on there.
- **Icons** answer to hover only when the movement says what the button does (`interact::gesture`: an arrow
  advances, "+" turns, the bin tilts). Any other icon stays still. A replaced icon pops in.
- **Marks are drawn**: the tick from left to right, the radio dot grows, the switch thumb stretches on its way.
- **A slider follows the hand exactly** while it is dragged. It only glides when the value jumps (a click far
  away, the keyboard).
- **Numbers roll** up or down with `Counter::animated`; bars ease with `ProgressBar::animated`.
- **Long lists stay instant**: tree, editor, tables, calendar cells, search results.
- **At rest nothing repaints.** Ask for a frame only while a spring moves. Two elements sharing an id share
  their springs and pull them two ways; `motion::Tug` stops that loop, but give them different ids anyway.
- **Reduce motion** makes all of it immediate. Read springs through `motion::glided` or `alive`, which obey it.
