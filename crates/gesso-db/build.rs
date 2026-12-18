// Re-expand sqlx::migrate! when a migration is added to an existing checkout.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
