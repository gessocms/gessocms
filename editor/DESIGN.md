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

## Colors

All colors are in `src/tokens.css`, each with its light and its dark value. Other stylesheets use the names, never a value of their own; `checks/colours.test.mjs` looks for that and for a contrast of at least 4.5:1 in both looks.

| Name | For |
| --- | --- |
| `--ink`, `--muted` | text, and text that matters less |
| `--bg`, `--surface`, `--wash`, `--wash-strong` | around panels, panels, what is selected or pointed at |
| `--line`, `--line-strong`, `--focus` | borders, borders of controls, the ring of the keyboard focus |
| `--accent`, `--accent-wash`, `--accent-line` | what is chosen on the canvas, links |
| `--good`, `--warn`, `--bad`, `--plan`, each with `-wash` | fine, look at this, wrong or gone for good, planned |
| `--signal` | the dot of the wordmark, nothing else |

People choose light, dark or the look of their device in Account. `src/ui/theme.ts` keeps the choice in the browser. The page on the canvas is the site, so it never changes with the editor.

## Layout and controls

- Use the 4px spacing scale. Prefer 8px between related controls, 12px from icon to label, 16px between fields, 24px inside panels and 32px between sections.
- Use surface for panels, bg for the surrounding area, wash for selection, line for boundaries and ink for primary text. Keep muted text readable. Pair status colors with words.
- Use small radii for compact rows, control radii for buttons and inputs, and panel radii for grouped content. Keep keyboard focus visible.
- Check changes at 390, 768 and 1440 px, in light and in dark. Verify that the font loads locally, long labels wrap and the page canvas retains its own styles.

## The frame

Every screen of the workspace stands in the frame of `src/pages/Library.tsx`: the menu, the search field and the bell, and one `h1` with the class `screen-title`. `src/pages/menu.ts` decides what the menu holds for a role; a new screen goes into a part of Design or Settings there, not into the menu. It keeps to eight entries at most, and to five for a contributor.

- An address that was ever in a link keeps working. `MOVED` in `src/pages/tabs.ts` says where a screen went.
- `--rail`, `--gutter`, `--bar` and `--foot` are the room that the menu, the margins, the top and the bottom bar of a phone take. Whatever sticks to an edge starts from them.
- A list that is empty says what will stand there. While it loads there is a `Skeleton`, and a failure names what did not load and offers to try again.
- `e2e/support/frame.ts` checks the screens of a working day with axe, and `e2e/support/jobs.ts` counts the actions of each everyday job, with a mouse and with the keyboard.

## The page editor

The page is what people came for. Everything around it stays quiet until it is of use.

- One thing is marked at a time: a frame of 2 px that fits the words in Edit, with a light edge so that it shows on every color. Names of blocks and a second frame belong to Build.
- Whoever writes sees the words. The tools fold into one small button beside them, and come back when the writing ends. No tool may cover another, or come up where the second click of a double one lands.
- What repeats is one thing to people: a price, a question, a person. In Edit a click beside its words means all of it, and from every text in it **Whole price** leads there. Its tools and its line in "On this page" use its own word: "Remove this price", never "Box".
- What is added to a section stands under its first words, in their column. Never beside them, and never among the entries of a list.
- "Add another" is a small button below the group it belongs to. It shows while the pointer or the cursor is there, and on a touch screen for each group of the page.
- The top bar holds the way back, the name and state of the page, Undo and Redo, Edit and Build, View, Publish and the menu. Anything new goes into the menu. Its places are fixed: while there is nothing to publish, View takes the room of Publish.
- A notice with Undo belongs to its own step, and goes with the next one. A small window beside a block never keeps a click from the page.
- "On this page" is a table of contents: the title of each section and a line on what it holds. Fields show in the section that somebody opens.
- On a phone there is one bar at the top and one at the bottom. The state shortens instead of wrapping, so nothing moves under the finger.
- After writing, and after publishing, the keyboard is where the work goes on, never back at the start of the document.
- `e2e/support/hands.ts` hits every tool at its own center, for every block and at three widths.

## Shared controls

Import from `src/ui/controls.tsx`. The editor loads `controls.css` once. Add layout rules to the feature stylesheet and keep visual states in the shared stylesheet.

- `Button` defaults to a secondary button with `type="button"`. Use `type="submit"` explicitly in forms. Reserve primary for the main action, ghost for low-emphasis actions and danger for destructive actions.
- `Input` and `Select` accept native attributes and events. Associate each with a label. Use a native select for a single choice and provide clear option text.
- Mount `Dialog` only while open. Supply a title and an onDismiss handler that unmounts it. Escape and the close button dismiss it. Put the safe choice first in confirmations.
- `Table` takes a required accessible caption and native table children. Supply column headings with scope. The focusable container scrolls horizontally on narrow screens.

`src/ui/kit.tsx` has what several screens need besides: `Field` (label, help and error of a control), `TabList`, `Empty`, `Skeleton`, `Badge` and `Card`. `announce` in `notice.tsx` says what just happened. Run `npm run dev` and open `/editor/kit.html` to see all of them in both looks.

See Team for role changes, Home for lists with what to do next, Workspace for form submission and ContentPanel for editable table rows.

## Words

Texts are in `src/words/en`; see [the architecture](../docs/ARCHITECTURE.md#editor). A label has one meaning, and a meaning has one label. `checks/labels.json` lists them:

- `meanings`: each label with one sentence that says what it stands for. A new label goes here.
- `retired`: words we no longer use in labels, and what to say instead.
- `old` and `undescribed`: labels from before the list. They may only get fewer.

## The ring

Gesso is the white primer that painters lay in many thin coats before the first stroke. The ring beside the sign-in form is made of 112 lines, the coats. The orange dot is the first stroke, and the full stop of the wordmark. Everything the ring does follows from that.

| When | What happens |
| --- | --- |
| The page opens | The lines are laid one by one, then the dot lands. Under two seconds, once for each time the page opens, and the form is usable all along. |
| The pointer is over the panel | The dot follows it and the lines bend towards it. A drag twists the ring, which finds its shape again. |
| A name or an email is typed | An orange pulse runs through the lines, one for each key. |
| A field with a secret has the focus | The ring closes over the dot. This is every field but the name and the email. |
| A sign-in is refused | The ring shakes and turns orange for a moment. The message at the field says why. |
| The sign-in worked | The lines run into the dot, which lands behind the wordmark, on top of a workspace that is loading already. |
| A first site gets its name | The ring takes the shape of that name, letter by letter. |

Rules for changes:

- It is decoration. It stays hidden from screen readers and out of the tab order, never takes the focus, and never says something that the form does not say in words.
- `ring.ts` is told that something happened, never what was typed. A test looks for ways around this.
- The still picture is what people see before the ring is loaded, if it does not load, and when they ask for reduced motion. A ring at rest looks exactly like it.
- What moves by itself rests within five seconds, and a hard drag within ten. After that nothing is drawn. The same goes for a hidden tab or a panel out of view.
- Nobody waits for it. It loads after the form, and after a sign-in it is gone within 600 ms, or sooner if the workspace is ready. Until then a click does nothing, because the workspace below it cannot be seen yet.
- The shape comes from `shapeOf`. Four values with eight steps each are kept in a range where every combination looks good. If you change a range, look at many names on one sheet.
- Do not draw it anywhere else. It belongs to the way in.
