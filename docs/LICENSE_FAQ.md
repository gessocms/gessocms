# Questions about the license

> **Draft, for legal review.** No lawyer has read this, and the maintainer has
> not confirmed it yet. It says what is meant, is not legal advice, and does not
> change the [license](../LICENSE). Do not rely on it for a decision that costs
> money.

Gesso is under the GNU Affero General Public License, version 3 only
(AGPL-3.0-only).

### Do the sites I make with Gesso fall under the AGPL?

No. Your texts, images and designs are yours, and so are the pages Gesso writes
from them. A published page contains small pieces that come from Gesso: the base
stylesheet, and the markup of blocks and starters. Those pieces are not meant to
put any condition on your site.

*For the lawyer: does this need a written exception, like the one of GCC or
Bison for their output? Which files would it name?*

### May I run Gesso for clients and charge for it?

Yes. If you run it unmodified, you owe nobody anything: not a fee, not a notice
on the site. Your clients and their visitors get no claim to your own code.

### What if I change Gesso?

If other people use your changed version over a network, for example because
clients sign in to its editor, offer those people its source code. A link in the
editor is enough. If only you use it, nothing changes for you.

*For the lawyer: do visitors of a published site "interact" with the program in
the sense of section 13, when Gesso itself serves the pages, forms and search?*

### Do my own templates and themes have to be open?

Templates and themes you make in the editor are content, like your texts. They
are yours. The starters that come with Gesso are part of Gesso.

*For the lawyer: a starter that somebody copied and changed.*

### And plugins, or programs that use the API?

A program that talks to Gesso over the REST or GraphQL API or receives its
webhooks is a separate work with any license you like.

Add-ons exist now, and each names its license in its file. Which licenses the
program of an add-on can have is **not decided yet**. It runs inside Gesso, but
it gets only a text and gives one back. `crates/gesso-addon`, which helps to
write one in Rust, is under the AGPL like the rest of Gesso.

*For the lawyer: is the program of an add-on a separate work? Should
`crates/gesso-addon` get a license that lets it be part of any program?*

### May I sell hosting for Gesso?

Yes. See above for changes.

### Can I get another license?

Contributors keep the rights to their work and give it under AGPL-3.0-only. There
is no agreement that would let the maintainers sell other licenses.

*For the lawyer: is the sentence in CONTRIBUTING.md enough as it is?*
