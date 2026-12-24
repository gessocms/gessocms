# Gesso editor design system

The editor loads `src/foundation.css` before feature styles. Change shared values there. The site canvas runs in a separate document, so each site's own typography stays independent.

## Typography

Geist Variable is bundled with the app and served locally. Its license ships in `public/geist-license.txt`. Retain the system fallbacks for scripts outside the bundled subsets.

| Role | Token | Default | Weight |
| --- | --- | --- | --- |
| Timestamp, helper | --text-caption | 12px | regular 400 |
| Sidebar, toolbar, field label | --text-ui | 13px | regular 400 |
| Body, list row | --text-body | 14px | regular 400 |
| Selected control, inline emphasis | --text-body | 14px | medium 500 |
| Panel subheading | --text-lead | 16px | medium 500 |
| Section | --text-section | 20px | heading 550 |
| Page title | --text-title | 26–32px | heading 550 |

Use relative font sizes, tabular numbers for changing metrics, and normal sentence case. Reserve the wordmark styling for the brand. Use 16px or larger for text entry on phones.

## Layout and controls

- Use the 4px spacing scale. Prefer 8px between related controls, 12px from icon to label, 16px between fields, 24px inside panels and 32px between sections.
- Use surface for panels, bg for the surrounding area, wash for selection, line for boundaries and ink for primary text. Keep muted text readable. Pair status colors with words.
- Use small radii for compact rows, control radii for buttons and inputs, and panel radii for grouped content. Keep keyboard focus visible.
- Check changes at desktop and mobile widths with the sidebar both expanded and collapsed. Verify that the font loads locally, long labels wrap and the page canvas retains its own styles.

## Shared controls

Import from `src/ui/controls.tsx`. The editor loads `controls.css` once. Add layout rules to the feature stylesheet and keep visual states in the shared stylesheet.

- `Button` defaults to a secondary button with `type="button"`. Use `type="submit"` explicitly in forms. Reserve primary for the main action, ghost for low-emphasis actions and danger for destructive actions.
- `Input` and `Select` accept native attributes and events. Associate each with a label. Use a native select for a single choice and provide clear option text.
- Mount `Dialog` only while open. Supply a title and an onDismiss handler that unmounts it. Escape and the close button dismiss it. Put the safe choice first in confirmations.
- `Table` takes a required accessible caption and native table children. Supply column headings with scope. The focusable container scrolls horizontally on narrow screens.

See Team for role changes, Overview for the page picker, Workspace for form submission and ContentPanel for editable table rows.

## The brush

Gesso is the white coat that a painter brushes on a canvas before the first color. The picture beside the sign-in form is that moment: a round brush in thin lines that has just laid a stroke, and under its tip the first color, the orange dot, which is also the full stop of the wordmark. Everything the brush does follows from that.

| When | What happens |
| --- | --- |
| The page opens | The brush comes in, paints its stroke, and touches down in the dot. Under two seconds, once for each time the page opens, and the form is usable all along. |
| The pointer is over the panel | The tip follows it with some weight, and the bristles bend and spring back. On its way to a pointer that has just come in, the brush is lifted; from there on a stroke stays behind and dries away: narrow and full when slow, wide and dry when fast. Pressed down, the brush paints in color. Let go, and it returns to the dot. |
| A name or an email is typed | A small dab: the hand goes down, the dot gives a little, and orange runs through the bristles, once for each key and the same for every key. |
| A field with a secret has the focus | The brush covers the dot and turns away from the form. This is every field but the name and the email. |
| A sign-in is refused | The brush shakes and all lines turn orange for a moment. The message at the field says why. |
| The sign-in worked | One sweep uncovers the wordmark, and the dot becomes its full stop, on top of a workspace that is loading already. |
| A first site gets its name | The brush and its stroke take the shape of that name, letter by letter. |

Rules for changes:

- It is decoration. It stays hidden from screen readers and out of the tab order, never takes the focus, and never says something that the form does not say in words.
- `brush.ts` is told that something happened, never what was typed. A test looks for ways around this.
- The still picture is what people see before the brush is loaded, if it does not load, and when they ask for reduced motion. A brush at rest looks exactly like it.
- Lines only, in one ink. The dot is the only filled shape. What the brush hides is taken away from the canvas, not painted over, because the panel is not the same color everywhere. The brush hides everything, also the dot. Only while its tip rests in the dot does the color show between the bristles.
- The bristles are what people see first, so they are its widest and darkest part. Bristles, metal and handle meet without a gap. At rest at least 30 units stay free on both sides.
- A stroke is never turned back on itself. After a sharp turn the brush begins a new one.
- What moves rests within two seconds, the arrival within three. After that nothing is drawn. The same goes for a hidden tab or a panel out of view. The trail has a fixed longest length.
- Nobody waits for it. It loads after the form, and after a sign-in it is gone within 600 ms, or sooner if the workspace is ready. Until then a click does nothing, because the workspace below it cannot be seen yet.
- The shape comes from `shapeOf`. Four values with eight steps each are kept in a range where every combination looks good and nothing leaves the picture. If you change a range, look at many names on one sheet.
- `public/brush.svg` is the picture for browsers without JavaScript. When the drawing changes, write what `still()` gives into it. A test compares them.
- Do not draw it anywhere else. It belongs to the way in.
