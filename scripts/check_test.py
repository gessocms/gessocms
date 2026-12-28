#!/usr/bin/env python3
"""Which checks scripts/check.py chooses. Runs none of them."""

import unittest

import check


def areas(*files):
    return check.areas(files)[0]


def commands(*files):
    return " ; ".join(command for _, command in check.steps(*check.areas(files)))


class Choice(unittest.TestCase):
    def test_a_crate_brings_the_crates_that_use_it(self):
        self.assertEqual(areas("crates/gesso-pictures/src/lib.rs"), {"gesso-pictures", "gesso-server", "gesso"})
        self.assertLessEqual({"gesso-core", "gesso-render", "gesso-db", "gesso-server", "gesso"}, areas("crates/gesso-core/src/lib.rs"))

    def test_a_file_brings_what_names_it(self):
        self.assertIn("gesso-server", areas("editor/src/words/en/auth.json"))
        self.assertIn("gesso-render", areas("editor/src/pages/siteLanguages.ts"))
        self.assertIn("editor", areas("crates/gesso-core/src/blocks.json"))
        self.assertIn("client", areas("crates/gesso-server/src/manage/openapi.json"))
        # Its commands are run by a test of the program.
        self.assertIn("gesso", areas("docs-site/content/run/backup.md"))

    def test_a_small_change_does_not_bring_everything(self):
        self.assertNotIn("gesso-server", areas("editor/src/pages/Home.tsx"))
        self.assertEqual(areas("bench/run.mjs"), {"release"})
        self.assertEqual(commands("CODE_OF_CONDUCT.md"), "")

    def test_what_decides_every_build_brings_every_crate(self):
        for file in ("Cargo.lock", "Cargo.toml", ".cargo/config.toml", "rust-toolchain.toml"):
            self.assertLessEqual(check.crates().keys(), areas(file), file)
        self.assertIn("cargo test --workspace", commands("Cargo.lock"))

    def test_a_file_without_a_rule_brings_everything(self):
        self.assertEqual(areas("something/new.txt"), {"all"})
        self.assertEqual(areas("crates/not-a-crate/src/lib.rs"), {"all"})

    def test_browser_tests(self):
        one = commands("e2e/tests/blog.e2e.ts")
        self.assertIn("e2e.config.ts tests/blog.e2e.ts", one)
        self.assertNotIn("e2e.editor.config.ts", one)
        both = commands("e2e/support/parity.ts")
        self.assertIn("e2e.config.ts", both)
        self.assertIn("e2e.editor.config.ts", both)

    def test_everything_is_everything(self):
        everything = " ; ".join(command for _, command in check.steps({"all"}))
        for part in ("cargo fmt", "clippy --workspace", "test --workspace", "npm run lint", "npm test", "check-editor-bundle", "check-docs-links",
                     "check-release", "e2e.config.ts", "e2e.editor.config.ts"):
            self.assertIn(part, everything)

    def test_every_file_of_the_repository_has_a_rule(self):
        self.assertEqual([file for file in check.git("ls-files", "-z") if areas(file) == {"all"}], [])


if __name__ == "__main__":
    unittest.main()
