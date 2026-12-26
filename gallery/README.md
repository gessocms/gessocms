# Gallery

Templates that people made and gave away. Each folder is one template file,
unpacked:

```text
gallery/
  open-day/
    template.json      what the pages are made of
    pictures/          the pictures it uses, nothing else
```

## Use one

Zip a folder and choose the zip in the editor, under **Design → Layouts → Use a
template file**:

```sh
cd gallery && zip -r open-day.gesso.zip open-day
```

You see its pages, what is in it and where its links lead before anything is
added. Its pages come as drafts.

## Add yours

1. In the editor, open **Design → Layouts → Make a template file**. Give it a
   name, say what it is for, who made it and under which licence.
2. Unzip the file into a new folder here. Its name says what the page is for, in
   lowercase letters, numbers and hyphens: `open-day`, `price-list`.
3. Open a pull request.

What a template needs:

- **A licence that lets others use it**, in `template.licence`. `CC0-1.0` asks
  for nothing in return. The pictures have to be yours, or free under the same
  licence.
- **Words somebody can replace.** No real people, addresses or telephone numbers.
  Numbers such as 0555 0100 belong to nobody.
- **Colors, spaces and type of the theme** (`var(--site-accent)`), so that it
  looks at home on every site.
- **A description for every picture** that shows something.
- **Nothing from elsewhere**: no pictures of other sites and no links to them.
- At most 1 MB for the whole folder.

`cargo test -p gesso-server gallery` checks all of it, the way a site checks a
file from a stranger. The format is described in
[Template files](https://docs.gessocms.com/build/template-files/).
