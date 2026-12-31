"""Checks test_scenarios.py itself: python scripts/test_scenarios_test.py"""
import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path

sys.dont_write_bytecode = True
import test_scenarios as tool

RUST = '''
// fn not_a_test() {}
const NAME: &str = "Outfit.esp";

#[test]
fn saves_the_file() {
    // Nothing is written yet.
    assert!(same("#[test] fn in_a_text() {}"));
}

#[cfg(unix)]
#[test]
fn links_are_refused() {
    assert_eq!(1, 1);
}

fn helper() {}
'''

TABLE = """| Feature | Expected | Test |
|---|---|---|
| Save | Written | {} |
"""


class Checks(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        (self.root / "docs").mkdir()
        self.code = self.root / "crates" / "one" / "src" / "lib.rs"
        self.code.parent.mkdir(parents=True)
        self.code.write_text(RUST, encoding="utf-8")

    def run_tool(self, check=False, test=None):
        if test is not None:
            (self.root / tool.FEATURES).write_text(TABLE.format(test), encoding="utf-8")
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            code = tool.run(self.root, check)
        return code, printed.getvalue()

    def test_only_real_tests_are_found(self):
        names = [test["name"] for tests in tool.collect(self.root).values() for test in tests]
        self.assertEqual(names, ["saves_the_file", "links_are_refused"])

    def test_tests_that_skip_windows_are_named(self):
        printed = self.run_tool()[1]
        self.assertIn("never runs on Windows: links_are_refused", printed)
        self.assertNotIn("never runs on Windows: saves_the_file", printed)

    def test_a_correct_map_passes(self):
        code, printed = self.run_tool(test="`saves_the_file`")
        self.assertEqual(code, 0, printed)
        self.assertIn("1 features, 0 without a test", printed)

    def test_a_renamed_test_is_an_error(self):
        self.run_tool(test="`saves_the_file`")
        self.code.write_text(RUST.replace("saves_the_file", "writes_the_file"), encoding="utf-8")
        code, printed = self.run_tool()
        self.assertEqual(code, 1)
        self.assertIn("saves_the_file, which does not exist", printed)

    def test_a_feature_without_a_test_is_reported_but_allowed(self):
        code, printed = self.run_tool(test="none: not built yet")
        self.assertEqual(code, 0)
        self.assertIn("no test: Save", printed)

    def test_an_empty_or_contradicting_cell_is_an_error(self):
        for cell in ["", "yes", "none, `saves_the_file`"]:
            self.assertEqual(self.run_tool(test=cell)[0], 1, cell)

    def test_check_fails_only_when_the_list_is_old(self):
        self.assertEqual(self.run_tool(check=True)[0], 1)
        self.assertFalse((self.root / tool.OUTPUT).exists())
        self.run_tool()
        self.assertEqual(self.run_tool(check=True)[0], 0)
        self.code.write_text(RUST + "\n#[test]\nfn one_more() {}\n", encoding="utf-8")
        self.assertEqual(self.run_tool(check=True)[0], 1)

    def test_two_tests_with_one_name_are_an_error(self):
        other = self.code.with_name("other.rs")
        other.write_text("#[test]\nfn saves_the_file() {}\n", encoding="utf-8")
        self.assertEqual(self.run_tool()[0], 1)


if __name__ == "__main__":
    unittest.main()
