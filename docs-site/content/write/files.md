+++
title = "Add a file, sound or film"
description = "Upload it to the library, then link to it or show it on a page."
weight = 10
[extra]
picture = "The media library with a picture selected, and the places that use it"
caption = "Used in lists every place that shows the file."
group = "Pages and posts"
+++

1. **Choose Media**
   Drop files on the library, paste them, or choose them.
2. **Select the file and check its name**
   Visitors get that name when they save a document.

<!-- picture -->

3. **Link to it**
   Click a button or a link on the page and choose **A file** under **Leads to**. For a film or a recording, add the block **Video** or **Recording** and choose the file.
4. **Choose Publish**

## What you can upload

| Kind | Formats | Largest file |
| --- | --- | --- |
| Images | JPEG, PNG, GIF, WebP, SVG | 25 MB |
| Documents | PDF, text, CSV, Word, Excel, PowerPoint, OpenDocument text and sheets, WebVTT captions | 50 MB |
| Audio | MP3, M4A, Ogg, WAV | 200 MB |
| Video | MP4, WebM | 200 MB |

Choose one or more files, drop them on the library or paste them. They are sent at once, one after the other; each shows how far it is and can be stopped. The server goes by what is in a file, not by its name or type, and refuses web pages, scripts, documents with macros and anything it does not know. Images are encoded again so that hidden data such as the place of a photo is gone, and get smaller sizes for small screens. Other files are kept as they are, so remove private details from them first.

**The library is not a safe.** Whoever knows the address of a file can open it, also before a page shows it. The addresses are long and nobody can guess them, but do not upload what must stay secret.

## Search and clean up

Filter the library by kind and format, and search it by name or description. Select a file to see its preview, size, length, and a download. Audio and video play there, and a PDF shows its pages. Change the name there too: it is what a visitor gets when saving a document. An image has its description there: a new one goes to the published pages that take it from the library without another publish, and an image with a description of its own on a page keeps that. **Copy the address** is for places that ask for a link. **Used in** lists every place that shows the original or a generated size: pages with their SEO images, content type items, the site header, footer, icon and saved components, forms, plugins, and changes that wait for review. For a page it says whether that is the draft, the published version, or both. Saved versions are counted below the list. External sites that link to the file are not known to Gesso. When choosing an image for a block, selecting a thumbnail inserts it directly.

**Unused only** finds files that none of these places use, saved page versions included. External sites can still depend on them. The filter never removes anything.

## Captions for a film

To add captions to a video, select it and choose **Upload captions** with a WebVTT file (`.vtt`) for each language. The language is taken from a name such as `tour.en.vtt`. The player in the library and videos in formatted text show them.

## Delete a file

Deleting a file that something still uses asks first and names the places. After **Delete anyway** visitors get those pages without the image, a link to it becomes plain text, and the publish panel says which pages and items still name a deleted file. An image inside an article goes with its caption. Uploading the same file again brings it back everywhere, a moment after the upload.

## If it went wrong

- **The file is refused.** Gesso goes by what is in a file, not by its name. Web pages, scripts and documents with macros are not taken.
- **The browser cannot read HEIC photos.** Open the photo on the device it is from, save or export it as JPEG, and upload that file. Safari can read them, so there you can upload the photo as it is.
- **It is too large.** Whoever runs the server can [raise the limit](@/run/settings.md).
- **No room is left.** Delete files that nothing uses: **Unused only** finds them.

## How pictures are made smaller

Photos of current phones often have 24 or 48 megapixels, far more than a page can show. Gesso takes a JPEG of up to 96 megapixels and keeps one of at most 16, turned the way the camera was held. One of 8064 × 6048 pixels becomes 4032 × 3024. A JPEG of up to 24 megapixels keeps its size. Other formats can have 24 megapixels, and no file more than 25 MB. These limits also hold for imports and the API, and whoever runs the server can [change them](@/run/settings.md).

A photo saved as HEIC or AVIF becomes a JPEG of at most 12 megapixels in your browser before it is sent. All current browsers read AVIF, and Safari also reads HEIC. An iPhone hands over a JPEG by itself.

For new PNG uploads and imports, Gesso tries a second lossless compression pass on each full-size image and responsive size up to 4 megapixels with a baseline encoding up to 4 MiB. It keeps the smaller encoding. This does not rewrite existing assets.

Every JPEG and PNG also gets a WebP version in each size, which published pages offer to browsers next to the original format. Photos are compressed at quality 80, typically to well under half the size of the JPEG. Drawings, logos, screenshots and transparent images stay lossless. A WebP version that is not smaller is dropped. Images uploaded before Gesso did this are converted in the background after an update, and the site is published again when they are done. Gesso does not write AVIF: with the encoders available in Rust, one 1600 px image takes about five times as long as WebP and saves about a quarter more.

The picture before a film plays has one address for all screens, so no browser can choose its size. Published pages name the largest version of up to 1600 pixels, as WebP if there is one. A picture that is not wider keeps its own size, and one with few colors and sharp edges keeps its file if the smaller version would be the larger file. On a large screen with a high resolution, a film over the whole width can look a little softer until it plays than the same photo in a picture block. The first picture of a page loads at once. That of a film further down waits until the film comes near the screen, in browsers that can do that, such as Chrome.
