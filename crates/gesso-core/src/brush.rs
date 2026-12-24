//! The brush on the sign-in page. Every site has one of its own.

/// Twelve bits of a site's name: three each for the bristles, the handle, the
/// lean and the stroke of its brush. The sign-in page gets these instead of the name,
/// which nobody outside may know before the site is published. `brushCode` in
/// `editor/src/auth/brushShape.ts` gives the same number.
#[must_use]
pub fn code(name: &str) -> u16 {
    // FNV-1a, folded so that every bit of the hash counts.
    let hash = name.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    ((hash ^ (hash >> 12) ^ (hash >> 24)) & 0xfff) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        code: u16,
    }

    // The editor's tests read the same file.
    #[test]
    fn gives_the_same_brush_as_the_editor() {
        let cases: Vec<Case> = serde_json::from_str(include_str!("brush_cases.json")).unwrap();
        assert!(cases.len() > 10);
        for case in cases {
            assert_eq!(code(&case.name), case.code, "{:?}", case.name);
        }
    }

    // Even a perfect hash leaves out a shape now and then with 10 names for each. With 24 it does not.
    #[test]
    fn uses_all_of_its_shapes() {
        let used: std::collections::HashSet<u16> =
            (0..100_000).map(|n| code(&format!("Site {n}"))).collect();
        assert_eq!(used.len(), 4096);
    }
}
