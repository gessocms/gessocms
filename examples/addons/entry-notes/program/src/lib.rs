//! Points out long titles, and writes and reads a list of titles in Markdown.

use gesso_addon::{CheckEntry, ExportEntries, File, Finding, ImportEntries, NewEntry};

/// `entries.check`
pub fn check(ask: CheckEntry) -> Result<Vec<Finding>, String> {
    let longest = ask.settings.number("longest").unwrap_or(60.0) as usize;
    let has = ask.entry.title.chars().count();
    if has <= longest {
        return Ok(Vec::new());
    }
    let note = Finding::new(format!("The title has {has} characters. {longest} fit."));
    Ok(vec![match ask.collection.title_field {
        Some(field) => note.at(field),
        None => note,
    }])
}

/// `entries.export`
pub fn write(ask: ExportEntries) -> Result<File, String> {
    let mut list = format!("# {}\n\n", ask.collection.name);
    for entry in ask.entries {
        list.push_str(&format!("- [{}](/{})\n", entry.title, entry.address));
    }
    Ok(File::Text(list))
}

/// `entries.import`: one entry for each line that starts with `- `.
pub fn read(ask: ImportEntries) -> Result<Vec<NewEntry>, String> {
    let File::Text(text) = ask.file else {
        return Err("This is no text.".into());
    };
    let title = |line: &str| {
        let line = line.trim().strip_prefix("- ")?;
        let words = match line
            .strip_prefix('[')
            .and_then(|rest| rest.split_once("]("))
        {
            Some((words, _)) => words,
            None => line,
        };
        Some(words.trim().to_owned()).filter(|words| !words.is_empty())
    };
    let titles = text.lines().filter_map(title);
    let entries = titles.map(|title| NewEntry {
        title,
        ..NewEntry::default()
    });
    Ok(entries.collect())
}

gesso_addon::export!(
    check_entry = check,
    export_entries = write,
    import_entries = read
);

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_addon::example;
    use serde_json::json;

    #[test]
    fn a_long_title_is_pointed_out() {
        let ask = |title: &str| {
            example(json!({ "settings": { "longest": 10 },
                "collection": { "slug": "news", "name": "News", "title_field": "title" },
                "entry": { "address": "news/a", "slug": "a", "title": title, "values": {} } }))
        };
        assert_eq!(check(ask("Short")).unwrap(), []);
        let found = check(ask("A long title")).unwrap();
        assert_eq!(found[0].message, "The title has 12 characters. 10 fit.");
        assert_eq!(found[0].field.as_deref(), Some("title"));
    }

    #[test]
    fn a_list_comes_back_as_it_was_written() {
        let collection = json!({ "slug": "news", "name": "News" });
        let entry = |slug: &str, title: &str| json!({ "address": format!("news/{slug}"), "slug": slug, "title": title });
        let file = write(example(
            json!({ "settings": {}, "format": "markdown", "collection": collection,
            "entries": [entry("a", "First"), entry("b", "Second")] }),
        ));
        let file = file.unwrap();
        let list = "# News\n\n- [First](/news/a)\n- [Second](/news/b)\n";
        assert_eq!(file, File::Text(list.into()));
        let text = format!("{list}- Third\n-\n");
        let found = read(example(
            json!({ "settings": {}, "format": "markdown", "collection": collection,
            "file": { "text": text } }),
        ));
        let titles: Vec<String> = found.unwrap().into_iter().map(|one| one.title).collect();
        assert_eq!(titles, ["First", "Second", "Third"]);
    }
}
