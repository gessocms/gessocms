Everything written on this website, as it was at one moment.

site.json            The website: name, languages, types of content with their
                     fields, menu and look, forms, and old addresses.
media.json           Every file of the library: its name in this ZIP, its first
                     name, its description, its size.
media/               The files themselves, as they were put into the library.
pages.json           Every page, shared part and layout, with all its blocks.
content/<type>.json  Every item of that type, with all its fields.
pages/               The pages as Markdown.
shared/              The shared parts as Markdown, such as header and footer.
content/<type>/      The items as Markdown.

The JSON files are complete. There, a picture or file is named by its id or by
its address, which media.json has both of, and another item by its id. When a
page or item is online and has a newer draft, the entry is the draft, and
"online" has what visitors see.

The Markdown files are for reading and for moving to another system. They have
what visitors see, or the draft when it was never online ("draft: true"). In
front stand the fields, in YAML; what only Gesso knows stands below "gesso". The
first text with formats is the body, all others are in front as Markdown. Links
to files lead to media/. What Markdown has no form for is HTML, and blocks
without words of their own, such as a form or a list of posts, are a comment.

Not in here: the trash, the history, the answers to forms, statistics, people
and their accounts, passwords and keys. A backup of Gesso has all of these.
