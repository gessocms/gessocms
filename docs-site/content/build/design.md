+++
title = "Design with sections and themes"
description = "Set the colors and the font once, build a page from sections, and change what a single block looks like."
weight = 65
[extra]
picture = "Build with the layers at the left, the page in the middle and the design settings at the right"
caption = "Build has the tools for the layout. Edit only shows what writers need."
group = "Most asked for"
+++

You need the right to change the design.

1. **Set the colors and the font**
   Open **Design**, then **Colors and fonts**. Everything on the site follows them. Choose **Publish changes**.
2. **Open a page and switch to Build**
   **Layers** shows what the page is made of.

<!-- picture -->

3. **Add a section**
   **Add** has the ready-made sections and the single blocks. Drag one to its place.
4. **Select a block and choose Design**
   Change space, size and color. Take a color of the site by its name: then the block changes with it.
5. **Look at it on a phone**
   The three signs at the top of the **Menu** switch the width. See [Tablet and phone](@/build/phone.md).
6. **Publish the page**

## Design settings

In **Build**, choose **Design** to adjust spacing, typography, color and layout. Changes apply to the canvas as you type. Undo and redo are in the top bar.

The canvas uses the stylesheet of the published site, so what you see is what visitors get. The colors, web font, header, menu and footer around your page are shown too. They are locked here: choose **Edit the menu**, **Edit the header** or **Edit the footer** at one to change it. A header or footer that is a shared part opens that part. An embed is shown as a card of the right size, because the canvas does not load other sites. The canvas menu also shows links to drafts, which visitors do not see.

Color, size, space and corner fields offer the names of your site first: open the button beside a field to choose one, such as **Accent** or **Extra large**. A block that uses a name changes with it. You can also type a value of your own, such as a hex color. Fields for sizes work out sums: `24+8` or `100/3`. The arrow keys go one step up or down.

**Text style** and **Button style** give a block the look of a style. Choosing one takes away the values of the block that would hide it. **Change “Main” everywhere** opens the style itself. Links and buttons can have values of their own for when they are **Pointed at** and when they have the **Keyboard focus**: choose the state above the fields. A visitor on a phone has no pointer, so nothing important should show only then.

A note appears under the color when the text is hard to read against what is behind it. It does not stop you.

The panel shows the few settings a kind of block needs most. **All settings** opens the rest, in groups: **Typography**, **Layout**, **Place in its box**, **Spacing**, **Size**, **Background**, **Border**, **Position**, **Effects** and **Movement**. Gradients, several shadows, blur, layers and a picture behind a section are there. This browser remembers that you opened them.

Behind **Other moments** is what a link or button looks like while it is pressed, after a visit or when it leads to the page people are on, and what a block looks like while the box around it is pointed at. **Movement** lets a block fade or rise into place when a visitor scrolls to it. Visitors who ask their device for less movement see the page without it, and so do those with an older browser.

## Colors, fonts and styles with a name

**Design → Colors and fonts** holds the names and styles, beside a page of your site in the look you are making. Visitors see it when you choose **Publish changes**.

- **Colors and font** has the colors and the font of the site, and your own colors under a name.
- **Sizes** are the sizes of text, the spaces and the corners to choose from. The fields show pixels, as most readers see them. For readers who set a larger text in their browser, the text of the site grows with it. A size of text can also grow with the screen. Below them are widths, shadows, fonts, weights and line heights.
- **Text styles** and **Button styles** change every block that uses the style, on all pages. A style can differ on tablets and phones, while pointed at, and with the keyboard focus.
- **Block styles** fit every kind of block, and a block can have several. Where two of them say something different, the one further down in this list wins. What a block says itself wins over both. The list says how many blocks have each one, and where. To start from a block you have, choose **Make a block style from this block** in its settings.
- **Icon and web font** holds the rest: the small picture in the browser tab, the web font and, for owners, code for the head of every page. The picture in the tab can be a PNG, JPEG, WebP, GIF or SVG, and should be square. Of a JPEG, PNG, WebP or still GIF that is 960 pixels wide or more, pages name a copy of 480 pixels. They keep the file you chose if the copy would be the larger file, and for an SVG and a moving GIF. A picture more than ten times as wide as high gets a larger copy, or keeps its file.

A name you made cannot be taken out while a page, layout, shared part or style uses it: Gesso says where. **Put back** gives a built-in name or style its first value again. A warning names the colors and styles that are hard to read, including while pointed at. A page looks as before until you give its blocks a name or a style. The pencil gives a name another one. Everything that uses it keeps its look.

**Design → Colors and fonts** sets the font, the text, paper and button colors, and the space around pages, and holds the [names and styles](#colors-fonts-and-styles-with-a-name) that blocks can use. Gesso works out the other shades, such as the color of small notes, so that they stay readable, and warns you when text and paper are too close. In the page editor, color fields offer the colors of the site by name (**Accent**, **Quiet text**). A block that uses one changes with it.

A page with a font or colors of its own does not follow them. **Colors and fonts** lists those pages. **Start from the look of the home page** takes them from what you have. **Use these colors and fonts on N pages** takes the font and colors off the drafts. Each page keeps a copy from before in its **History**. A single text with a color of its own keeps it. Gesso names the ones that are hard to read, there and before you publish a page. Your live site changes when you publish the pages.

## If it went wrong

- **A color looks wrong in one place only.** That block has a color of its own. Choose the color of the site by its name instead.
- **You changed the look for everybody and regret it.** **History** beside **Publish changes** shows the last 20 looks. **Bring this look back** puts one online.
- **A block does not react.** Look in **Layers** for the box around it. Often the setting is there.
- **Nothing helps.** **Undo**, or an older version under **Menu**, **History**.

## Work faster

In **Build** the page has more tools than in **Edit**. Whatever you do with the pointer has a way with the keyboard, and screen readers hear what was done.

- **Menu of a block.** Right-click it, choose the three dots in its tools, or press Shift+F10. It holds what fits the block: turn it into another kind, put a box around it, copy its look, make a shared part of it.
- **Several blocks.** Click with Shift or Ctrl/Cmd, or drag a frame from an empty place around them. With the keyboard, hold Shift with Up or Down. You can move, copy, wrap and remove them together, and what you set in **Design** goes to all of them.
- **Copy the look.** Ctrl/Cmd+Alt+C takes the styles of a block, Ctrl/Cmd+Alt+V gives them to those selected.
- **Handles.** Drag the small bars at a block for the space inside and below it, the gap, its width, and the line between two columns. They stop at the spaces of your site, at parts of the whole width and at twelfths for columns. Hold Alt to drag without stops. With the focus on a handle the arrows change it, with Shift in larger steps. Escape leaves it as it was.
- **Add between two blocks.** Point at the gap and choose **+**. In a text that is still empty, type `/` and then what you want.
- **Below the page** you see where the block is, and can go to what is around it. Set the width of the page there or drag its edge, and make it larger or smaller with `+`, `-`, `0` for the whole width and `1` for the real size. **Rulers** measure in pixels of the page.
- **Commands.** Ctrl/Cmd+K finds every action by its name, beside pages and posts. `?` shows the keys.

Copied blocks can be pasted on another page and in another tab.

Switch to **Build** for the full layer tree, design controls, content types and AI tools. Select **Edit** to return to writing.

## Fonts from the web

Under **Design → Colors and fonts → Icon and web font**, paste the address of a font from Google Fonts, Bunny Fonts, Fontshare or Adobe Fonts. Gesso downloads the font when you save and serves it from your site, so visitors never contact the font service. If the download fails, pages link to the service and the panel says why; **Try again** repeats it. Adobe Fonts are always linked, because their licence does not allow copies.

## Good to know

Choose **Publish changes** before leaving these screens. The menu, header, footer, colors and what stands around every page have no draft: they are on your published pages right away. A shared part has a draft of its own, which you publish like a page. **History** beside the button shows the last 20 looks on a page of your site and says what differs, and **Bring this look back** puts one online again. A folder you made with `gesso publish --out` changes when you [export again](@/write/publish.md).
