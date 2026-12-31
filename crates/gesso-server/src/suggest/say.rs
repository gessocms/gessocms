//! Every sentence of the service, in one place. An app reads them, and may
//! repeat them to a person.

pub(crate) const FIND: &str = "Look for it with find_content.";
pub(crate) const FIND_FILE: &str = "Look for files with find_content in media.";
pub(crate) const EMPTY: &str = "(empty)";
pub(crate) const EMPTY_REQUIRED: &str = "(empty, required)";
pub(crate) const NO_FILE: &str = "(no file yet)";
pub(crate) const NO_ADDRESS: &str = "(no address yet)";
pub(crate) const NO_LINK: &str = "(leads nowhere)";
pub(crate) const NO_ALT: &str = "(alt missing)";
pub(crate) const NOT_LOADED: &str = "(not loaded yet)";
pub(crate) const DECORATION: &str = "(decoration)";
pub(crate) const WAITS: &str = "(not shown until it has words)";
pub(crate) const PART: &str = "(shared part)";
pub(crate) const FIXED: &str = "(the same on every page)";
pub(crate) const HIDEABLE: &str = "(a page can leave it out)";
pub(crate) fn looks(looks: &[&str]) -> String {
    format!("(variants: {})", looks.join(", "))
}
pub(crate) const REPEATS: &str = "(its blocks repeat for each entry)";
pub(crate) const NO_DESCRIPTION: &str = "(missing)";

pub(crate) fn no_file(address: &str) -> String {
    format!("There is no file {address}, or its address is too short to tell.")
}
pub(crate) fn nothing_at(thing: &str) -> String {
    format!("Nothing is at \"{}\".", clip(thing, 200))
}
pub(crate) fn closest(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        names => format!("Close to it: {}.", names.join(", ")),
    }
}
pub(crate) fn no_ref(address: &str, part: &str) -> String {
    format!("{address} has no \"{}\".", clip(part, 80))
}
pub(crate) fn several_refs(address: &str, part: &str) -> String {
    format!("{address} has several blocks that end in \"{part}\".")
}
pub(crate) fn beside(address: &str, name: &str) -> String {
    format!("It belongs to the whole page: read {address}, or set it with \"at\": \"{address}\", \"name\": \"{name}\".")
}
pub(crate) fn read_again(address: &str) -> String {
    format!("Read {address} again: blocks may have been removed since.")
}
pub(crate) fn more(address: &str) -> String {
    format!("\n[There is more. Go on with read_content at {address}]")
}

/// The first `most` characters.
pub(crate) fn clip(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// `A button`, `An image`.
fn a(kind: &str) -> String {
    let article = match kind.starts_with(['a', 'e', 'i', 'o']) {
        true => "An",
        false => "A",
    };
    format!("{article} {kind}")
}

/// `a, b and c`.
pub(crate) fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// Of one edit.
pub(crate) mod edit {
    pub(crate) fn plain_beside(like: &str) -> String {
        format!("What was added does not have the style of {like} beside it. For one more like that, use do repeat with it in \"at\": it copies the style.")
    }
    use super::{clip, list};

    pub(crate) fn which(at: usize, of: usize) -> String {
        format!("Edit {at} of {of}: ")
    }
    pub(crate) const NO_ADDRESS: &str = "\"at\" is missing.";
    pub(crate) const ADDRESS: &str =
        "\"at\" is an address such as /pricing#0aww, posts/my-post#body or media/4k2p6x#alt.";
    pub(crate) const DOS: &str =
        "\"do\" is one of set, replace_text, repeat, insert, move, remove and trash.";
    pub(crate) const KNOWN: &str =
        "An edit has at, do, name, value, find, with, place, blocks, from and texts.";
    pub(crate) const NO_BLOCK: &str = "This needs one block, and \"at\" names the whole page.";
    pub(crate) const NO_BLOCK_NEXT: &str = "Add #ref of the block, as read_content shows it.";
    pub(crate) const ITEM_FIELD: &str = "This needs a field of the entry.";
    pub(crate) const ITEM_ONLY: &str =
        "An entry has fields and no blocks: use set, replace_text or trash.";
    pub(crate) const FILE_ONLY: &str = "Of a file only the alt text can be set.";
    pub(crate) fn file_waits(address: &str) -> String {
        format!("{address} is not loaded yet, so its alt text cannot change.")
    }
    pub(crate) const FILE_WAITS_NEXT: &str =
        "Add it again with the right alt text, or set alt on the image that shows it.";
    pub(crate) const PLACES: &str = "\"place\" is before, after or inside.";
    pub(crate) const PLACES_BESIDE: &str = "\"place\" is before or after for a copy.";
    pub(crate) const PLACE_PAGE: &str = "In a whole page something can only go inside.";
    pub(crate) const NO_FIND: &str = "replace_text needs \"find\" and \"with\".";
    pub(crate) const NO_FROM: &str = "move needs \"from\", the ref of the block to move.";
    pub(crate) const FROM_ELSEWHERE: &str = "A block cannot move to another page.";
    pub(crate) const INTO_ITSELF: &str = "A block cannot move into itself.";
    pub(crate) const NO_BLOCKS: &str = "insert needs \"blocks\", a list with at least one block.";
    pub(crate) const NO_VALUE: &str = "set needs \"value\". Use null to take a value away.";
    pub(crate) const FIND_TWICE: &str =
        "Give the ref of the block in \"at\", or a longer piece of the text.";
    pub(crate) const FIND_READ: &str =
        "Read the block again, and send the text exactly as it is there.";
    pub(crate) const EVEN: &str = "Insert or remove whole rows, give every row one cell more or less in the same call, or set the text of a cell to \"\".";
    pub(crate) fn uneven(address: &str) -> String {
        format!("The rows of the table at {address} would not have the same number of cells any more, so what is in them would stand under the wrong headings.")
    }
    pub(crate) const SAME: &str =
        "Everything is like that already, so there is nothing to suggest.";
    pub(crate) const TRASHED: &str = "An edit before this one moves it to the trash.";
    pub(crate) const TRASH_WHOLE: &str =
        "trash is for a whole page or entry. Take a block away with remove.";
    pub(crate) const REMOVE_WHOLE: &str =
        "remove is for a block. Move a whole page or entry to the trash with trash.";

    pub(crate) fn removed(part: &str) -> String {
        format!("An edit before this one took \"{part}\" away.")
    }
    pub(crate) fn not_do(name: &str) -> String {
        format!("There is no \"{}\" to do.", clip(name, 60))
    }
    pub(crate) fn unknown(name: &str) -> String {
        format!("An edit has no \"{}\".", clip(name, 60))
    }
    pub(crate) fn no_text(find: &str) -> String {
        format!("\"{}\" is not there.", clip(find, 200))
    }
    pub(crate) fn closest_text(text: &str) -> String {
        format!("The closest text there is \"{}\".", clip(text, 300))
    }
    pub(crate) fn twice(find: &str, count: usize, refs: &[&str]) -> String {
        let find = clip(find, 100);
        format!("\"{find}\" is there {count} times: in {}.", list(refs))
    }
    pub(crate) fn texts(most: usize, slots: &str) -> String {
        match most {
            0 => "The copy has no texts.".to_owned(),
            1 => format!("The copy has room for one text: {slots}."),
            most => format!("The copy has room for {most} texts: {slots}."),
        }
    }
    pub(crate) fn cannot_hold(kind: &str) -> String {
        format!("{} holds no other blocks.", super::a(kind))
    }
}

/// Of a value.
pub(crate) mod value {
    use super::{clip, list};

    pub(crate) fn no_name(kind: &str, name: &str) -> String {
        format!("{} has no \"{}\".", super::a(kind), clip(name, 60))
    }
    pub(crate) fn names(names: &[&str], styles: bool) -> String {
        let styles = if styles { ", and style.<name>" } else { "" };
        match names {
            [] if styles.is_empty() => "Nothing of it can be set by an app.".to_owned(),
            [] => "Only style.<name> of it can be set by an app.".to_owned(),
            names => format!("It has {}{styles}.", list(names)),
        }
    }
    pub(crate) fn wrong(name: &str, value: &str) -> String {
        format!("\"{name}\" cannot be {}.", clip(value, 200))
    }
    pub(crate) const TEXT: &str = "It has to be text.";
    pub(crate) const ONE_LINE: &str = "It has to be one line.";
    pub(crate) const FLAG: &str = "It has to be true or false.";
    pub(crate) const LEVEL: &str = "It has to be a number from 1 to 6.";
    pub(crate) const NUMBER: &str = "It has to be a number.";
    pub(crate) const LINK: &str = "A link is a page such as /pricing, an entry such as posts/my-post, a file such as media/4k2p6x, #name of a place on the page, or an address that starts with https://, mailto: or tel:.";
    pub(crate) const EMBED: &str = "It is a street and town for a map, or the address of a YouTube or Vimeo video, a place in Google Maps or a page of Calendly.";
    pub(crate) const ANCHOR: &str = "It has to be letters, digits and hyphens.";
    pub(crate) const PICTURE: &str =
        "Pictures and files come from the media library, such as media/4k2p6x.";
    pub(crate) const ADD_MEDIA: &str =
        "Find one with find_content in media, or suggest a new one with add_media.";
    pub(crate) fn other_change(address: &str) -> String {
        format!("{address} is not loaded yet, and it comes with another change.")
    }
    pub(crate) fn other_change_next(set: &str) -> String {
        format!("Pass \"change\": \"{set}\", or add the file to this change.")
    }
    pub(crate) const FORM: &str = "It has to be a form of this site, such as form/4k2p.";
    pub(crate) const PART: &str = "It has to be a shared part of this site, such as part/4k2p.";
    pub(crate) const BINDING: &str = "\"binding\" is an object: {\"collection\":\"posts\"} with an optional \"list\":{\"limit\":6} on a list, and {\"collection\":\"posts\",\"field\":\"title\"} on a block in it. A button or link takes \"props\":{\"href\":\"$url\"}.";
    pub(crate) const NO_BINDING: &str = "This kind of block cannot show a field.";
    pub(crate) const STYLE: &str =
        "A style is one CSS value, such as 24px, 50%, #0c6b4d or var(--site-space-m).";
    pub(crate) fn no_state(kind: &str, state: &str) -> String {
        format!("{} is never \"{state}\".", super::a(kind))
    }
    pub(crate) fn states(states: &[&str]) -> String {
        format!("It can have a style for {}.", list(states))
    }
    /// In which order the parts of the name of a style stand.
    pub(crate) fn moments(prop: &str, states: &[&str], enter: bool) -> String {
        let enter = match enter {
            true => format!(" enter:{prop} stands alone."),
            false => String::new(),
        };
        let states = match states {
            [] => String::new(),
            states => format!(", then one of {}", list(states)),
        };
        format!("In front of {prop} can stand, in this order: tablet or mobile, then dark{states}, each with a colon behind it.{enter}")
    }
    pub(crate) const LOOK: &str =
        "It has to be the name of one style: get_site with part design lists them.";
    pub(crate) const CLASSES: &str = "It has to be names of block styles with a space between two: get_site with part design lists them.";
    pub(crate) const OWN: &str = "\"own\" is what this page says differently in the shared part, by the refs that read_content shows for the part: {\"0aww\":{\"text\":\"…\",\"href\":\"…\"}}. A block takes text, href, src and alt, and \"hidden\":true.";
    pub(crate) const ADDON_FIELDS: &str = "\"fields\" is what the block says, by the names that get_site with part blocks lists: {\"title\":{\"text\":\"…\"},\"photo\":{\"src\":\"media/…\"},\"rows\":{\"list\":[{\"day\":{\"text\":\"…\"}}]}}. What you leave out stays.";
    pub(crate) const ADDON_BLOCK: &str = "It has to be the name of a block that an add-on of this site brings: get_site with part blocks lists them.";
    pub(crate) fn own_block(part: &str, block: &str) -> String {
        format!("{part} has no \"{}\".", clip(block, 80))
    }
    pub(crate) fn own_fixed(block: &str) -> String {
        format!("\"{block}\" is the same on every page.")
    }
    pub(crate) fn own_shown(block: &str) -> String {
        format!("No page can leave out \"{block}\".")
    }
    pub(crate) fn own_next(part: &str) -> String {
        format!("Suggest it for {part} itself, and it changes on every page that shows it.")
    }
    pub(crate) fn no_looks(part: &str) -> String {
        format!("{part} has one look only.")
    }
    pub(crate) const KEPT: &str =
        "Every {{keep …}} line stands for something that Markdown cannot say. Put it back, on a line of its own.";
    pub(crate) const KEPT_NEXT: &str =
        "To take it away, use do remove with that id in \"at\", such as posts/my-post#k3f9.";
    pub(crate) const NO_KEEP: &str = "Leave it out: it was not in this text.";
    pub(crate) const DESIGN: &str = "Only people who may change the design can do that.";
    pub(crate) const DESIGN_NEXT: &str =
        "Leave the look as it is, or use a ready-made section or a copy of a block with repeat.";
    pub(crate) const NO_CHARACTER: &str = "It has a character that cannot be stored.";

    pub(crate) fn options(options: &[&str]) -> String {
        format!("It has to be one of {}.", list(options))
    }
    pub(crate) fn range(min: Option<f64>, max: Option<f64>) -> String {
        match (min, max) {
            (Some(min), Some(max)) => format!("It has to be a number from {min} to {max}."),
            _ => NUMBER.to_owned(),
        }
    }
    pub(crate) fn lost(what: &[String]) -> String {
        format!("The new text leaves out {}.", clip(&what.join(", "), 400))
    }
    pub(crate) fn no_keep(what: &str) -> String {
        format!("{{{{keep {what}}}}} does not stand for anything here.")
    }
    pub(crate) fn keep_in_line(what: &str) -> String {
        format!("{{{{keep {what}}}}} has to stand on a line of its own.")
    }
    pub(crate) const NO_HTML: &str =
        "Write Markdown. For the sign itself put a backslash in front: \\<.";
    pub(crate) fn html(what: &str) -> String {
        format!("A text cannot hold the HTML \"{}\".", clip(what, 100))
    }
    pub(crate) fn bad_link(what: &str) -> String {
        format!("The link \"{}\" leads nowhere.", clip(what, 200))
    }
    /// `what` is in quotes, with its hidden characters written out.
    pub(crate) fn unseen(what: &str) -> String {
        format!(
            "The link {} has characters that nobody sees.",
            clip(what, 200)
        )
    }
    pub(crate) fn picture(what: &str) -> String {
        format!("\"{}\" is no file of the media library.", clip(what, 200))
    }
    pub(crate) fn wrong_file(what: &str, kind: &str) -> String {
        format!("{what} is of the kind \"{kind}\".")
    }
    pub(crate) fn no_page(what: &str) -> String {
        format!("{what} has no page of its own to link to.")
    }
    pub(crate) fn design(what: &str) -> String {
        format!("{what} belongs to the design.")
    }
    pub(crate) fn no_style(name: &str) -> String {
        format!("There is no style \"{}\".", clip(name, 60))
    }
    pub(crate) fn dead_link(href: &str) -> String {
        format!("{href} is no page of this site yet.")
    }
}

/// Of new blocks.
pub(crate) mod block {
    use super::clip;

    pub(crate) const SHAPE: &str = "A block is {\"kind\":\"heading\",\"level\":2,\"text\":\"…\"} or a ready-made section {\"section\":\"…\",\"texts\":{…}}. Blocks inside a box go into \"blocks\".";
    pub(crate) const NEXT: &str = "get_site with part blocks lists all of them.";
    pub(crate) const TOO_MANY: &str = "That is more than one change can hold.";
    pub(crate) const POINTS: &str = "The lines of a list are its blocks: {\"kind\":\"list\",\"marks\":\"ticks\",\"blocks\":[{\"kind\":\"text\",\"text\":\"One\"}]}. Points within a text are Markdown there.";
    pub(crate) const ROWS: &str = "The rows of a table are its blocks, and each is a container with one text for each column: {\"kind\":\"table\",\"blocks\":[{\"kind\":\"container\",\"blocks\":[{\"kind\":\"text\",\"text\":\"One\"}]}]}.";
    pub(crate) const UNEVEN: &str = "The rows of a table have the same number of cells. An empty cell is {\"kind\":\"text\",\"text\":\"\"}.";
    pub(crate) const ENTRIES: &str = "It shows the entries of a collection by itself: give it a \"binding\", and \"blocks\" that repeat for each entry.";

    pub(crate) fn which(at: usize) -> String {
        format!("Block {at}: ")
    }
    pub(crate) fn unknown(kind: &str) -> String {
        format!("There is no kind of block \"{}\".", clip(kind, 60))
    }
    pub(crate) fn kinds(kinds: &[&str], sections: &[&str]) -> String {
        let kinds = format!("Kinds: {}.", kinds.join(", "));
        match sections {
            [] => kinds,
            sections => format!("{kinds} Ready-made sections: {}.", sections.join(", ")),
        }
    }
    pub(crate) fn no_section(name: &str) -> String {
        format!("There is no ready-made section \"{}\".", clip(name, 60))
    }
    pub(crate) fn sections(names: &[&str]) -> String {
        format!("There are {}.", names.join(", "))
    }
    pub(crate) fn no_text(section: &str, name: &str) -> String {
        format!("The section \"{section}\" does not take \"{name}\" like this.")
    }
    pub(crate) fn examples(section: &str, names: &str) -> String {
        format!("The section \"{section}\" still has its example words for {names}.")
    }
    pub(crate) fn texts(names: &str) -> String {
        format!("Its texts are {names}.")
    }
}

/// Of the languages of a site.
pub(crate) mod translate {
    pub(crate) const ONE_LANGUAGE: &str = "This site has one language.";
    pub(crate) const ADD_LANGUAGE: &str =
        "An owner of the site adds others in the settings of the site.";
    pub(crate) const WHICH_LANGUAGE: &str = "Say in \"language\" which one it is in.";
    pub(crate) const NO_BLOCKS: &str =
        "A translation has the blocks of the original, so \"blocks\" cannot be sent with it.";
    pub(crate) const FILL_IT: &str =
        "Create it first. Then set each text with edit_content, in the same change.";
    pub(crate) const NO_FILE: &str = "A file has no translation.";
    pub(crate) const NO_DESCRIPTION: &str =
        "The original has no description, so yours was left out. Set it with edit_content.";
    pub(crate) const REFUSED: &str = "This translation cannot be made.";
    pub(crate) const MISSING: &str = "not translated yet:";
    pub(crate) const OUTDATED: &str = "translated before the original changed:";

    pub(crate) fn languages(all: &[&str]) -> String {
        format!("Languages of this site: {}.", all.join(", "))
    }
    pub(crate) fn no_language(asked: &str) -> String {
        format!("This site is not in \"{}\".", super::clip(asked, 30))
    }
    pub(crate) fn other_kind(of: &str, kind: &str) -> String {
        format!("{} is of the kind {kind}.", super::clip(of, 120))
    }
    pub(crate) fn no_text(name: &str) -> String {
        format!(
            "\"{}\" is not a text of the original.",
            super::clip(name, 60)
        )
    }
    pub(crate) fn note(title: &str, language: &str) -> String {
        format!("{title} in {language}")
    }
    pub(crate) fn translation_of(at: &str) -> String {
        format!("translation of {at}")
    }
    pub(crate) fn translations(there: &[String], missing: &[&str]) -> String {
        let there = match there {
            [] => "none".to_owned(),
            there => there.join(", "),
        };
        match missing {
            [] => format!("translations: {there}"),
            missing => format!("translations: {there}; not in {}", missing.join(", ")),
        }
    }
    pub(crate) fn not_in(missing: &[&str]) -> String {
        format!("not in {}", missing.join(", "))
    }
    pub(crate) fn and_more(rest: usize) -> String {
        format!(" and {rest} more")
    }
}

/// Of pages, entries and changes.
pub(crate) mod whole {
    use super::clip;
    use gesso_db::change_sets::State;

    pub(crate) const FIELDS: &str = "Of a whole page these can be set: title, slug, description and search_title. For a block add its #ref.";
    pub(crate) const NO_ADDRESS: &str = "This has no address and no search text of its own.";
    pub(crate) const TITLE: &str = "A title is one line of 1 to 120 characters.";
    pub(crate) const ADDED: &str = "added:";
    pub(crate) const TO_TRASH: &str = "goes to the trash";
    /// What leads to a page that goes to the trash.
    /// In the middle of a sentence, in the place of an address.
    pub(crate) const THE_MENU: &str = "the menu";
    pub(crate) fn leading(all: &[String]) -> Option<String> {
        const SOME: usize = 8;
        let mut some: Vec<String> = all.iter().take(SOME).cloned().collect();
        if all.len() > SOME {
            some.push(format!("{} more", all.len() - SOME));
        }
        let some: Vec<&str> = some.iter().map(String::as_str).collect();
        let named = super::list(&some);
        match all.len() {
            0 => None,
            1 => Some(format!("This still leads here: {named}.")),
            _ => Some(format!("These still lead here: {named}.")),
        }
    }
    pub(crate) const DESCRIPTION: &str = "A description has up to 160 characters.";
    pub(crate) const SLUG: &str = "A slug is made of lower-case letters, digits and hyphens, with / between the parts of a path.";
    pub(crate) const NAMES: &str = "get_site with part design lists the names there are.";
    pub(crate) const FREE_SLUG: &str = "Choose another one, or leave it out.";
    pub(crate) const NO_NOTE: &str =
        "Say in \"note\" in one sentence what this does, for the person who decides.";
    pub(crate) const MANY_EDITS: &str = "Split them into several calls with the same change.";
    pub(crate) const NEW_CHANGE: &str = "Leave \"change\" out to start a new one.";
    pub(crate) const OPEN_NEXT: &str =
        "Wait until a person has decided about some of them, or take one back with undo_change.";
    pub(crate) const READ_AGAIN: &str = "Read it again and suggest it for what is there now.";
    pub(crate) const REVIEW: &str = "Ask the person to look at the change and keep it.";
    pub(crate) const FIELDS_OF_PAGE: &str =
        "A page takes \"blocks\", and an entry of a collection takes \"fields\".";
    pub(crate) const MUCH: &str =
        "That is too much at once. About 60,000 characters fit, with everything around the words.";
    pub(crate) const MANY_STEPS: &str = "One change holds up to 256 steps for one page.";
    pub(crate) fn full(most: usize) -> String {
        format!("A page holds up to {most} blocks, and this would be more, with everything that is on it now.")
    }
    pub(crate) const FULL_NEXT: &str =
        "Take something out first, or put the rest on a page of its own with create_content.";
    pub(crate) const DEEP: &str = "Blocks stand at most 32 deep in each other.";
    pub(crate) const DEEP_NEXT: &str = "Leave out boxes that hold only one box.";
    pub(crate) const FULL_BOX: &str = "One box holds up to 512 blocks.";
    pub(crate) const FULL_BOX_NEXT: &str = "Put the rest into another box.";
    pub(crate) const MUCH_NEXT: &str =
        "Send the first part, and the rest in further calls with the same change.";
    pub(crate) const MUCH_ELSEWHERE: &str =
        "Send the first part, and the rest in another change: leave \"change\" out there.";
    pub(crate) const LONG_TEXT: &str =
        "This text is too long. One block takes up to 32,000 characters.";
    pub(crate) const LONG_TEXT_NEXT: &str = "Make several blocks of it.";
    pub(crate) const LONG_FIELD: &str = "This text is too long. A text can hold 512 KB.";
    pub(crate) const LONG: &str = "Split the change into several.";

    pub(crate) const OWN_DRAFT: &str = "(a new draft of this change, with these edits in it)";
    pub(crate) const ONLY_SUGGESTED: &str = "(suggested: the page itself is as it was)";

    pub(crate) fn suggested(id: &str, note: &str, link: &str) -> String {
        let note = super::super::outline::quoted(note);
        format!("change {id} {note} waits for a person to decide: {link}")
    }
    pub(crate) fn state(state: State) -> &'static str {
        match state {
            State::Open => "open",
            State::Kept => "kept",
            State::PartlyKept => "kept in part",
            State::Discarded => "discarded",
            State::Published => "published",
            State::Expired => "expired",
        }
    }
    pub(crate) fn new_note(kind: &str, title: &str) -> String {
        match kind {
            "page" => format!("New page: {title}"),
            kind => format!("New in {kind}: {title}"),
        }
    }
    pub(crate) fn by(app: &str) -> String {
        format!("by {app}")
    }
    pub(crate) fn also(rest: &str) -> String {
        format!("Also: {rest}")
    }
    pub(crate) fn steps(address: &str) -> String {
        format!("That is more than one change can hold for {address}.")
    }
    /// Both values have to be whole: what is cut here is cut where they are the
    /// same.
    pub(crate) fn from_to(was: &str, now: &str) -> String {
        if was == now {
            return format!("{} (as before)", clip(now, 200));
        }
        let from = differs_at(was, now);
        format!("{} => {}", part(was, from, 200), part(now, from, 400))
    }
    /// For what is only understood whole, such as the entries of a menu.
    pub(crate) fn instead(was: &str, now: &str) -> String {
        match was == now {
            true => from_to(was, now),
            false => format!("{} => {now}", clip(was, 200)),
        }
    }
    /// Where to start so that the first difference is seen, with some words
    /// before it. `None` when it is near the start.
    fn differs_at(was: &str, now: &str) -> Option<usize> {
        let same = (was.char_indices().zip(now.chars())).take_while(|((_, a), b)| a == b);
        let same: Vec<(usize, char)> = same.map(|(at, _)| at).collect();
        if same.len() <= 120 {
            return None;
        }
        let near = &same[same.len() - 60..];
        // Not in the middle of a word, or of an escaped character.
        let space = near.iter().position(|(_, c)| *c == ' ');
        near.get(space.map_or(0, |at| at + 1)).map(|(at, _)| *at)
    }
    fn part(text: &str, from: Option<usize>, most: usize) -> String {
        match from.and_then(|from| text.get(from..)) {
            Some(rest) => format!("…{}", clip(rest, most)),
            None => clip(text, most),
        }
    }
    pub(crate) fn gone(was: &str) -> String {
        format!("removed: {}", clip(was, 200))
    }
    pub(crate) fn moved(short: &str, line: &str) -> String {
        format!("moved: [{short}] {}", clip(line, 200))
    }
    pub(crate) fn empty_note(at: usize) -> String {
        format!("A note has 1 to {at} characters.")
    }
    pub(crate) fn many_edits(count: usize, most: i64) -> String {
        format!("One call takes 1 to {most} edits, and this one has {count}.")
    }
    pub(crate) fn no_change(id: &str) -> String {
        format!("There is no change \"{}\" of this app.", clip(id, 40))
    }
    pub(crate) fn closed(id: &str, state: &str) -> String {
        format!("The change {id} is {state}, so nothing can be added to it.")
    }
    pub(crate) fn many_open(most: i64) -> String {
        format!("{most} changes of this app are waiting for a person, and that is the most.")
    }
    pub(crate) fn changed(address: &str, by: &str) -> String {
        format!("{by} changed the same part of {address} since.")
    }
    pub(crate) fn decided(address: &str) -> String {
        format!("A person has already decided about {address} in this change.")
    }
    pub(crate) fn no_kind(kind: &str) -> String {
        format!("There is no collection \"{}\".", clip(kind, 60))
    }
    pub(crate) fn kinds(names: &[&str]) -> String {
        match names {
            [] => "\"kind\" is page: this site has no collections.".to_owned(),
            names => format!("\"kind\" is page, or one of {}.", names.join(", ")),
        }
    }
    pub(crate) fn no_field(kind: &str, name: &str) -> String {
        format!("An entry of {kind} has no field \"{}\".", clip(name, 60))
    }
    pub(crate) fn fields(names: &[&str]) -> String {
        format!("It has {}, and slug and description.", names.join(", "))
    }
    pub(crate) fn not_kept(id: &str) -> String {
        format!("No person has kept the change {id} yet.")
    }
    pub(crate) fn holds(address: &str, count: i64, who: &str) -> String {
        let edits = if count == 1 { "change" } else { "changes" };
        format!("{address} also holds {count} {edits} by {who} that nobody has published.")
    }
    pub(crate) const HOLDS_NEXT: &str = "A person can publish the page with everything in it.";
    pub(crate) const UNSAID_NEXT: &str =
        "Ask the person for what belongs there and suggest it. A person can also publish the page as it is.";
    pub(crate) const MAY_NOT_EDIT: &str =
        "The person this connection belongs to may not change drafts.";
    pub(crate) const ASK_OWNER: &str = "An owner can give them another role.";
    pub(crate) const MAY_NOT_PUBLISH: &str =
        "The person this connection belongs to may not publish.";
    /// Something that is not online, by its address.
    pub(crate) fn first_day(address: &str) -> String {
        format!("Visitors do not see {address} yet, and a person decides when they do.")
    }
    pub(crate) const FIRST_DAY_NEXT: &str = "Ask the person to publish it in the editor. After that you can publish what they keep of it.";
    pub(crate) const SOMEBODY: &str = "somebody";
    pub(crate) fn needs_review(address: &str) -> String {
        format!("{address} needs an approval before it goes online, and has none.")
    }
    pub(crate) fn closed_for_good(id: &str, state: &str) -> String {
        format!("The change {id} is {state}, so there is nothing to publish.")
    }
    pub(crate) const REVIEW_NEXT: &str = "Ask a person to send it to review in the editor.";
    pub(crate) const ONLINE_SINCE: &str = "The menu, the design and redirects are online since a person kept them, and nothing else of this change is waiting.";
    pub(crate) const WAITS_FOR_APPROVAL: &str = "The menu and the design of this change wait for an approval, and nothing else of it is waiting.";
    pub(crate) const APPROVAL_NEXT: &str = "A person approves it in the editor, on Home.";
    pub(crate) const CHANGED_SINCE: &str = "Somebody has changed the menu, the design or the redirects of this change since, and nothing else of it is waiting.";
    pub(crate) const STANDS: &str = "read_change says how it stands.";
    /// For the person who decides.
    pub(crate) fn over(state: State) -> &'static str {
        match state {
            State::Open => "This suggestion is open already.",
            State::Kept => "This suggestion is kept already.",
            State::PartlyKept => "This suggestion is kept in part already.",
            State::Discarded => "This suggestion is discarded already.",
            State::Published => "This suggestion is published already.",
            State::Expired => "This suggestion has expired.",
        }
    }
    pub(crate) fn added_to(app: &str) -> String {
        format!("{app} has changed this suggestion since you opened it. Look at it again.")
    }
    pub(crate) fn same_place(by: &str) -> String {
        format!("The same place was changed by {by} since. Compare both before you keep it.")
    }
    pub(crate) fn in_trash(title: &str) -> String {
        let title = clip(title, 80);
        format!("\"{title}\" is in the trash. Put it back first, or discard the suggestion for it.")
    }
    pub(crate) fn trashed(title: &str) -> String {
        let title = clip(title, 80);
        format!("\"{title}\" is in the trash. Put it back first.")
    }
    pub(crate) fn not_again(title: &str) -> String {
        let title = clip(title, 80);
        format!("\"{title}\" was changed at the same place since. Its history has every earlier version.")
    }
    pub(crate) fn not_back(title: &str, by: &str) -> String {
        let title = clip(title, 80);
        format!("The same place on \"{title}\" was changed by {by} since. Its history has every earlier version.")
    }
    pub(crate) const NOTHING_KEPT: &str = "Nothing of this change is waiting to go online.";
}

/// Of what an example or the AI left open in a text.
pub(crate) mod unsaid {
    /// Texts that are named. The rest is counted.
    const SOME: usize = 4;

    fn named(all: &[String]) -> String {
        let some = all.iter().take(SOME);
        let mut out: Vec<String> = some
            .map(|text| super::clip(&crate::suggest::outline::seen(text.clone()), 60))
            .collect();
        if all.len() > SOME {
            out.push(format!("{} more", all.len() - SOME));
        }
        out.join(", ")
    }

    /// "6 texts and 3 prices are still from an example: …"
    pub(crate) fn examples(texts: usize, prices: usize, pictures: usize, all: &[String]) -> String {
        let counts = [(texts, "text"), (prices, "price"), (pictures, "picture")];
        let counted = counts.iter().filter(|(count, _)| *count > 0);
        let counted: Vec<String> = counted
            .map(|(count, one)| gesso_db::audit::counted(*count, one))
            .collect();
        let counted: Vec<&str> = counted.iter().map(String::as_str).collect();
        let named = match all {
            [] => String::new(),
            all => format!(": {}", named(all).replace('\n', " ")),
        };
        let counted = super::list(&counted);
        match texts + prices + pictures {
            1 => format!("{counted} is still from an example{named}."),
            _ => format!("{counted} are still from an example{named}."),
        }
    }

    pub(crate) fn open(all: &[String]) -> String {
        match all {
            [one] => format!("{one} is still to be filled in."),
            all => format!("{} are still to be filled in.", named(all)),
        }
    }
}

/// Of a change that is there.
pub(crate) mod tell {
    pub(crate) const WAITING: &str = "waits for a person";
    pub(crate) const KEPT: &str = "kept: it is in the draft";
    pub(crate) const TRASHED: &str =
        "in the trash since: nobody can keep this until a person puts it back";
    pub(crate) const ONLINE: &str = "kept, and online";
    pub(crate) const APPROVAL: &str = "kept, and waits for an approval";
    pub(crate) const STILL: &str =
        "taken back in the draft, and visitors read it until somebody publishes the page";
    pub(crate) const TAKEN_BACK: &str = "taken back";
    pub(crate) fn planned(at: &str) -> String {
        format!("kept, and goes online {at}")
    }
    pub(crate) const NEW_DRAFT: &str = "a new draft: read it at its address";
    pub(crate) const NONE_OPEN: &str = "No change of this app waits for a person.";
    pub(crate) const GONE: &str = "is not there any more";

    pub(crate) fn until(at: &str) -> String {
        format!("until {at}")
    }
    pub(crate) fn review(link: &str) -> String {
        format!("A person decides about it at {link}")
    }
    pub(crate) fn reply(name: &str, said: &str) -> String {
        format!("{name} answered: {said}")
    }
    pub(crate) fn since(name: &str) -> String {
        format!("Changed by {name} since")
    }
    pub(crate) fn fix(problem: &str) -> String {
        format!("to fix: {problem}")
    }
    pub(crate) fn no_alt(count: usize) -> String {
        match count {
            1 => "One picture has no description (alt).".to_owned(),
            count => format!("{count} pictures have no description (alt)."),
        }
    }
    pub(crate) fn now(text: &str) -> String {
        format!("(now {text})")
    }
}

/// Of a page or an entry that is read. The states are those of the editor.
pub(crate) mod read {
    pub(crate) const PAGE: &str = "page";
    pub(crate) const PART: &str = "shared part";
    pub(crate) const DESIGN: &str = "layout of every entry";
    pub(crate) const DRAFT: &str = "Draft";
    pub(crate) const LIVE: &str = "Live";
    pub(crate) const CHANGED: &str = "Live. Changes not published";
    pub(crate) const IN_REVIEW: &str = "in review";
    pub(crate) const CHANGES_REQUESTED: &str = "changes requested";
    pub(crate) const APPROVED: &str = "approved";
    pub(crate) const AS_VISITORS: &str = "(as visitors see it)";
    pub(crate) const NOT_PUBLIC_NEXT: &str = "Leave out \"live\" to read the draft.";

    pub(crate) fn entry(collection: &str) -> String {
        format!("entry of {}", super::super::outline::quoted(collection))
    }
    pub(crate) fn scheduled(at: &str) -> String {
        format!("Scheduled: {at}")
    }
    pub(crate) fn planned(at: &str) -> String {
        format!("Live. Changes go online {at}")
    }
    pub(crate) fn unread(app: &str) -> String {
        format!("made by {app}, not read yet")
    }
    pub(crate) fn at(path: &str) -> String {
        format!("at {path}")
    }
    pub(crate) fn not_public(address: &str) -> String {
        format!("Visitors do not see {address}: it was never published, or is offline.")
    }
}

/// Of a search.
pub(crate) mod find {
    pub(crate) const MENU: &str = "menu";
    pub(crate) const EVERY_PAGE: &str = "header or footer";
    pub(crate) const PART_AROUND: &str = "shared part on every page";
    pub(crate) const SHARED_PICTURE: &str = "picture for shared links";
    pub(crate) const ONLY_DRAFT: &str = " (only in the draft)";
    pub(crate) const ONLY_LIVE: &str = " (only in what visitors see)";
    pub(crate) const NONE: &str = "No match.";
    pub(crate) const TOO_SHORT: &str = "\"text\" is too short or too long to look for.";
    pub(crate) const LENGTH: &str = "2 to 200 characters.";
    pub(crate) const NOTHING_ASKED: &str = "There is nothing to look for.";
    pub(crate) const FILTERS: &str = "At least one of text, links_to, missing, in and status.";
    pub(crate) const CURSOR: &str = "\"after\" is not a cursor of find_content.";
    pub(crate) const CURSOR_NEXT: &str =
        "Take it from the last line of the answer before, or leave it out.";
    pub(crate) const LEFT_OUT: &str =
        "Not searched: form answers, comments, older versions, the trash, and words inside pictures and files.";
    pub(crate) const LEFT_OUT_PART: &str =
        "Not searched: menu, header and footer, form answers, comments, older versions and the trash.";
    pub(crate) const ONLY_MEDIA: &str =
        "Only files were searched, by name and alt text, not what is inside them.";

    pub(crate) fn parts(collections: &[&str]) -> String {
        let all = match collections {
            [] => String::new(),
            all => format!("a collection ({}), ", all.join(", ")),
        };
        format!("\"in\" is {all}a path such as /docs/, or media.")
    }
    pub(crate) fn redirect(source: &str) -> String {
        format!("redirect  {source} leads there")
    }
    pub(crate) fn more(count: usize, cursor: &str) -> String {
        match count {
            0 => format!("[No match so far, and the search is not at its end. Go on with after: \"{cursor}\"]"),
            _ => format!("[There may be more. Go on with after: \"{cursor}\"]"),
        }
    }
}

/// Of the menu, the look and redirects.
pub(crate) mod site {
    use super::super::outline::quoted;
    use super::clip;

    /// In the place of an address.
    pub(crate) const SITE: &str = "whole site";
    pub(crate) const ON_KEEP: &str = "visitors see it as soon as a person keeps it";
    pub(crate) const NOTHING: &str = "There is nothing to change in this call.";
    pub(crate) const ALLOWED: &str = "Pass at least one of menu, design and redirects.";
    pub(crate) const NO_DESIGN: &str =
        "The person this connection belongs to may not change the design.";
    pub(crate) const NO_MENU_RIGHT: &str =
        "The person this connection belongs to may not change the menu.";
    pub(crate) const NO_REDIRECT_RIGHT: &str =
        "The person this connection belongs to may not add redirects.";
    pub(crate) const ASK_SOMEBODY: &str = "Tell the person, who can ask somebody who may.";
    pub(crate) const ABOVE: &str = "Put the entry above first, and pass its label as \"under\".";
    pub(crate) const NO_ENTRIES: &str = "(no entries)";
    pub(crate) const UNSET: &str = "(not set)";
    pub(crate) const NAMES: &str = "get_site with part design lists every name with its value.";
    pub(crate) const VALUE: &str = "A value is a text, and null takes the site's own value away.";
    pub(crate) const SOURCE: &str = "\"from\" is an old address of this site, such as /old-page.";
    pub(crate) const LEADS_TO: &str =
        "\"to\" has to be a page or an entry with an address of its own, such as /pricing or posts/my-post.";
    pub(crate) const FREE: &str = "Only an address where nothing answers can lead somewhere else.";

    pub(crate) fn nothing_above(under: &str) -> String {
        format!(
            "There is no entry {} above to stand under.",
            quoted(&clip(under, 60))
        )
    }
    pub(crate) fn under(label: &str) -> String {
        format!(" (under {label})")
    }
    pub(crate) const TRASH_FIRST: &str = "It can lead somewhere else once that is in the trash: suggest that first with do trash in edit_content, and pass its change here. A person keeps both together.";
    pub(crate) const LEADS_TO_ITSELF: &str = "It cannot lead to itself.";
    pub(crate) const LISTED: &str =
        "A person can take it off the list there: Old web addresses in Google and sharing of that page.";

    pub(crate) fn leads(from: &str, to: &str, before: Option<&str>) -> String {
        let before = before.map_or(String::new(), |to| format!(" (now it leads to {to})"));
        format!("[redirect] {from} leads to {to}{before}")
    }
    pub(crate) fn trash_first(from: &str, title: &str) -> String {
        format!(
            "The address /{from} belongs to {} until that is in the trash. Keep both, or the redirect waits.",
            quoted(title)
        )
    }
    pub(crate) fn not_online(to: &str, from: &str) -> String {
        format!("{to} is not online, so /{from} leads nowhere until it is.")
    }
    pub(crate) fn no_name(name: &str) -> String {
        format!("The design has no {}.", quoted(&clip(name, 60)))
    }
    pub(crate) fn close(names: &str) -> String {
        format!("There is {names}.")
    }
    pub(crate) fn entry(label: &str) -> String {
        format!("Menu entry {}: ", quoted(&clip(label, 60)))
    }
    pub(crate) fn redirect(from: &str) -> String {
        format!("Redirect from {}: ", quoted(&clip(from, 200)))
    }
    pub(crate) fn not_text(name: &str) -> String {
        format!("{} needs another value.", quoted(&clip(name, 60)))
    }
    pub(crate) fn many_entries(most: usize) -> String {
        format!("A menu can have at most {most} entries.")
    }
    pub(crate) fn many_redirects(most: usize) -> String {
        format!("One call can bring at most {most} redirects.")
    }
    pub(crate) fn bad_source(why: &str) -> String {
        format!("This address cannot lead on: {why}.")
    }
    pub(crate) const ASKED_ALREADY: &str = "Another change of the menu or the design by you still waits for an approval. Wait until somebody has decided about it, or take it back.";
    pub(crate) const TAKEN_BACK: &str = "Taken back with the suggestion.";
    pub(crate) const MENU: &str = "The menu";
    pub(crate) fn changed_since(title: &str) -> String {
        format!(
            "{} was changed again since, so it stays as it is. The screen Design changes it.",
            quoted(title)
        )
    }
    pub(crate) fn asked_by(app: &str, note: &str) -> String {
        format!("Suggested by {app}: {note}")
    }
}

/// Of a file that a change brings. A person reads some of these in the review.
pub(crate) mod files {
    use super::super::outline::quoted;

    pub(crate) const NAME: &str = "A file needs a name, such as shop-front.jpg.";
    pub(crate) const URL: &str = "\"url\" is not an address that a file can be loaded from.";
    pub(crate) const URL_ALLOWED: &str =
        "A whole address of up to 2,000 characters that starts with https:// and has no password in it.";
    pub(crate) const SLOW: &str = "The other site took too long.";
    pub(crate) const NOT_THERE: &str = "Nothing is at its address any more.";
    pub(crate) const NOT_GIVEN: &str = "The other site does not give it out.";
    pub(crate) fn answered(code: u16) -> String {
        format!("The other site answered with error {code}.")
    }
    pub(crate) const TOO_LATE: &str =
        "Somebody has decided about this file meanwhile, or it is here already.";
    pub(crate) const NOT_KEPT: &str = "came with a suggestion that nobody kept";
    pub(crate) const ARRIVED: &str = "The file has arrived.";

    pub(crate) fn long_alt(most: usize) -> String {
        format!("\"alt\" can have up to {most} characters.")
    }
    pub(crate) fn note(name: &str) -> String {
        format!("Add the file {}", quoted(name))
    }
    pub(crate) fn many(most: i64) -> String {
        format!("A change brings at most {most} files.")
    }
    pub(crate) fn waits(url: &str) -> String {
        format!("It is loaded from {url} when a person keeps the change, and not before.")
    }
    pub(crate) fn send(address: &str) -> String {
        format!(
            "Send the file itself with PUT to {address} within one hour. The address works once."
        )
    }
    pub(crate) fn expected() -> &'static str {
        "The app has not sent this file yet."
    }
    pub(crate) fn use_it(address: &str, set: &str) -> String {
        format!("Show it with {address} as src of an image, or as the value of a field, in calls with \"change\": \"{set}\".")
    }
    pub(crate) fn brought(app: &str, mime: &str, bytes: i64) -> String {
        format!("by {app}: {mime} {bytes}B")
    }
    pub(crate) fn awaited(app: &str) -> String {
        format!("A file on it comes with a suggestion of {app} and is not here yet. Keep the suggestion first, or visitors do not get the file.")
    }
    pub(crate) fn not_loaded(name: &str) -> String {
        format!(
            "The file {} is not loaded yet. Try again, or discard it to keep the rest.",
            quoted(name)
        )
    }
    pub(crate) fn not_sent(name: &str, app: &str) -> String {
        format!(
            "{app} has not sent the file {} yet. Wait for it, or discard it to keep the rest.",
            quoted(name)
        )
    }
    pub(crate) fn failed(name: &str, why: &str) -> String {
        // The reasons of other parts are no whole sentences.
        let mut why = why.trim_end_matches('.').to_owned();
        if let Some(first) = why.get(..1) {
            why = first.to_uppercase() + &why[1..];
        }
        format!(
            "The file {} could not be loaded. {why}. Try again, or discard it to keep the rest.",
            quoted(name)
        )
    }
    pub(crate) fn other_kind(name: &str) -> String {
        format!(
            "The file {} is of another kind than its name says.",
            quoted(name)
        )
    }
}

pub(crate) mod told {
    pub(crate) fn moments(states: &str, may: &str, enter: &str) -> String {
        format!(
            "In front of the name of a style can stand, in this order and each with a colon behind it: tablet \
             (screens of 768 pixels and less) or mobile (480 and less), then dark (only in dark mode), then one \
             state, as in mobile:flex-direction, dark:color or mobile:dark:hover:color. States: {states}. In dark \
             mode and in a state only these change: {may}. enter: stands alone, as in enter:opacity. It is where a \
             block comes from when it scrolls into view, and takes {enter}.\n\
             \"look\" takes the name of one style of the site for a heading, a text, a link or a button, and \"classes\" of \
             any block the names of block styles with a space between two.\n\
             Prefer the names of the site, such as var(--site-space-m), to values of your own: they follow its \
             design and dark mode, and a plain color does not."
        )
    }
}
