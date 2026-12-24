fn main() {
    // Re-expand sqlx::migrate! when a migration is added to an existing checkout.
    println!("cargo:rerun-if-changed=migrations");
    // The repository sets this in .cargo/config.toml, the image in its Dockerfile.
    println!("cargo:rerun-if-env-changed=LIBSQLITE3_FLAGS");
    let flags = std::env::var("LIBSQLITE3_FLAGS").unwrap_or_default();
    if !flags.contains("SQLITE_DEFAULT_MEMSTATUS=0") {
        println!(
            "cargo:warning=SQLite is built without -DSQLITE_DEFAULT_MEMSTATUS=0 in \
             LIBSQLITE3_FLAGS, so requests that read at the same time slow each other down"
        );
    }
}
