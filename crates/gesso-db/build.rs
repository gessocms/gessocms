fn main() {
    // Re-expand sqlx::migrate! when a migration is added to an existing checkout.
    println!("cargo:rerun-if-changed=migrations");
    // The repository sets this in .cargo/config.toml, the image in its Dockerfile.
    println!("cargo:rerun-if-env-changed=LIBSQLITE3_FLAGS");
    let flags = std::env::var("LIBSQLITE3_FLAGS").unwrap_or_default();
    for (flag, without) in [
        (
            "SQLITE_DEFAULT_MEMSTATUS=0",
            "requests that read at the same time slow each other down",
        ),
        (
            "SQLITE_ENABLE_QPSG",
            "every query is planned again each time",
        ),
    ] {
        if !flags.contains(flag) {
            println!(
                "cargo:warning=SQLite is built without -D{flag} in LIBSQLITE3_FLAGS, so {without}"
            );
        }
    }
}
