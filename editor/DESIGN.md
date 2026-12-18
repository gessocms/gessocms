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
