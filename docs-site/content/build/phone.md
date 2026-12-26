+++
title = "Tablet and phone"
description = "One page, three widths. Change only what should be different on a smaller screen."
weight = 71
[extra]
picture = "A page in the width of a phone, with its columns below each other"
caption = "What you change here counts on phones only."
group = "The look"
+++

1. **Open the page in Build, and choose the phone at the top of the Menu**
   Or type 390 at **Width** below the page.

<!-- picture -->

2. **Select what does not fit**
   For columns, set the direction or the number of columns in **Design**.
3. **Go back to the computer**
   Nothing changed there.
4. **Publish**

## How the widths work together

The device buttons choose which screens a style change applies to. They are at the top of the **Menu**:

| Device | Applies to |
| --- | --- |
| Desktop | every screen size |
| Tablet | 768 px and narrower |
| Phone | 480 px and narrower |

The phone view is 390 px wide and the tablet view 768 px. In **Edit** they only show the page, and what you change there **applies to all screens**. Styles for one kind of screen are in **Build**.

Tablet and phone start from the wider sizes. Change a field in **Phone** and only phones change. A field set for the current device has a **Reset** button that goes back to the wider value, and **Reset all** clears every one on the block. On a wider device, the panel notes which fields are set separately for a smaller one. Only styles can differ per device; text and images are the same everywhere.

For columns that should stack on a phone, set **Direction** to column in **Phone**, or turn on **Wrap** for all sizes.

## If it went wrong

- **A change on the phone also changed the computer.** The computer was still chosen. Choose **Undo**.
- **You want the phone to follow the computer again.** Clear the value in **Design**: the wider one counts again.
- **The page can be moved sideways on a phone.** Something has a fixed width. Look for a width in pixels.
