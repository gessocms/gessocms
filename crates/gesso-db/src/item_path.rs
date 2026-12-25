//! The path of an item in SQL, as [`gesso_core::languages::item_path`] has it.

/// Path of the item with slug `$slug` below `$route`, both SQL. The folder of a
/// language in the slug, `pt/ola`, goes in front: `pt/blog/ola`.
#[macro_export]
macro_rules! item_path {
    ($route:literal, $slug:literal) => {
        concat!(
            "iif(instr(",
            $slug,
            ", '/') > 0, substr(",
            $slug,
            ", 1, instr(",
            $slug,
            ", '/')) || ",
            $route,
            " || substr(",
            $slug,
            ", instr(",
            $slug,
            ", '/')), ",
            $route,
            " || '/' || ",
            $slug,
            ")"
        )
    };
}
