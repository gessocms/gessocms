//! How a release is built, see `[profile.release]` in the `Cargo.toml` of the
//! workspace. A build that breaks these rules works, but is large or slow.

use toml::{Table, Value};

#[test]
fn a_release_is_joined_for_speed_and_built_small() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml");
    let all: Table = std::fs::read_to_string(file).unwrap().parse().unwrap();
    let release = &all["profile"]["release"];
    let packages = release["package"].as_table().unwrap();
    let level = |name: &str| packages.get(name).map(|p| &p["opt-level"]);
    let small = Value::from("s");

    // The last step follows the package of the command. Built small, it takes a
    // PNG 1.4 to 2.5 times the work and a sign-in 1.4 times.
    assert_eq!(release["opt-level"], Value::from(3));
    assert!(
        level("gesso").is_none(),
        "with a line of its own, cargo leaves the symbols in the program"
    );

    // What is not named is small. "*" does not mean our own crates, so each of
    // them says what it is.
    assert_eq!(level("*"), Some(&small));
    // The server is by far the largest of ours, and mostly waits.
    assert_eq!(level("gesso-server"), Some(&Value::from("z")));
    for member in all["workspace"]["members"].as_array().unwrap() {
        let name = member.as_str().unwrap().trim_start_matches("crates/");
        assert!(
            name == "gesso" || level(name).is_some(),
            "{name} has no line in [profile.release.package]"
        );
    }
}
