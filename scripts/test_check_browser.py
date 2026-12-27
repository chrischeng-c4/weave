#!/usr/bin/env python3
"""Tests of check-browser.py. They need no browser and no Cargo."""
import contextlib
import importlib.util
import io
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SPEC = importlib.util.spec_from_file_location(
    "check_browser", Path(__file__).with_name("check-browser.py")
)
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)


def case(name, marker):
    return f'#[tokio::test]\n#[ignore = "{marker}"]\nasync fn {name}() {{}}\n'


class CheckBrowser(unittest.TestCase):
    def run_script(self, browser, source, skipped=()):
        """Runs the script on one package. Its fake Cargo passes each test that
        it is asked for, but not the ones in `skipped`."""
        self.commands = []
        self.browsers = []
        with tempfile.TemporaryDirectory() as folder:
            tests = Path(folder) / "tests"
            tests.mkdir()
            (tests / "all.rs").write_text(source, encoding="utf-8")
            package = {"name": "app", "manifest_path": f"{folder}/Cargo.toml"}
            names = check.CASE.findall(source)

            def cargo(command, **_):
                self.commands.append(command)
                self.browsers.append(check.os.environ.get("WEAVE_BROWSER"))
                if "--list" in command:
                    out = "".join(f"{name}: test\n" for name in names)
                else:
                    asked = [n for n in names if n in command] if "--exact" in command else names
                    out = "".join(f"test {n} ... ok\n" for n in asked if n not in skipped)
                return subprocess.CompletedProcess(command, 0, stdout=out)

            printed = io.StringIO()
            with (
                mock.patch.dict(check.os.environ),
                mock.patch.object(check, "packages", return_value=[package]),
                mock.patch.object(check.subprocess, "run", side_effect=cargo),
                contextlib.redirect_stdout(printed),
            ):
                check.main(["--browser", browser] if browser else [])
            return printed.getvalue()

    ALL = (
        case("only_chromium", "needs Chromium")
        + case("two", "needs Chromium or Firefox")
        + case("every", "needs any browser")
    )

    def test_chromium_runs_every_marker_and_is_the_default(self):
        for browser in (None, "chromium"):
            self.assertIn("Verified 3 tests in chromium", self.run_script(browser, self.ALL))
            self.assertIn("--include-ignored", self.commands[-1])
            self.assertEqual(self.browsers[-1], "chromium")

    def test_firefox_runs_exactly_its_tests(self):
        self.assertIn("Verified 2 tests in firefox", self.run_script("firefox", self.ALL))
        last = self.commands[-1]
        self.assertEqual({"two", "every"} & set(last), {"two", "every"})
        self.assertNotIn("only_chromium", last)
        self.assertEqual(self.browsers[-1], "firefox")

    def test_safari_runs_exactly_the_tests_for_any_browser(self):
        self.assertIn("Verified 1 tests in safari", self.run_script("safari", self.ALL))
        last = self.commands[-1]
        self.assertIn("every", last)
        self.assertNotIn("two", last)
        self.assertNotIn("only_chromium", last)
        self.assertIn("--test-threads=1", last)
        self.assertEqual(self.browsers[-1], "safari")

    def test_a_test_that_did_not_run_is_a_failure(self):
        for browser in ("chromium", "firefox"):
            with self.assertRaisesRegex(SystemExit, "app skipped .*'two'"):
                self.run_script(browser, self.ALL, skipped=["two"])
        with self.assertRaisesRegex(SystemExit, "app skipped .*'every'"):
            self.run_script("safari", self.ALL, skipped=["every"])

    def test_an_unknown_marker_is_a_failure(self):
        for marker in ("needs Firefox", "needs chromium", "slow"):
            with self.assertRaisesRegex(SystemExit, f"[Uu]nknown marker.*{marker}"):
                self.run_script("chromium", self.ALL + case("odd", marker))
        with self.assertRaisesRegex(SystemExit, "[Uu]nknown marker"):
            self.run_script("firefox", self.ALL + "#[test]\n#[ignore]\nfn bare() {}\n")

    def test_a_marker_in_another_form_is_a_failure(self):
        for attribute in (
            '#[ignore = r"needs any browser"]',
            '#[cfg_attr(unix, ignore = "needs any browser")]',
            '#[ignore = "needs any browser" /* why */]',
            '#[ ignore = "needs any browser"]',
            '#[test] #[ignore = "needs any browser"]',
            '#[cfg_attr(\n    unix,\n    ignore = "needs any browser"\n)]',
        ):
            for browser in ("chromium", "firefox"):
                with (
                    self.subTest(attribute=attribute, browser=browser),
                    self.assertRaisesRegex(SystemExit, "[Uu]nknown marker"),
                ):
                    self.run_script(browser, self.ALL + f"{attribute}\nfn odd() {{}}\n")

    def test_a_comment_about_a_marker_is_not_one(self):
        source = '//! `#[ignore = r"other"]`\n/// #[ignore]\n' + self.ALL
        self.assertIn("Verified 3 tests", self.run_script("chromium", source))

    def test_no_test_for_the_browser_is_a_failure(self):
        with self.assertRaisesRegex(SystemExit, "No tests for firefox"):
            self.run_script("firefox", case("only_chromium", "needs Chromium"))
        with self.assertRaisesRegex(SystemExit, "No tests for safari"):
            self.run_script("safari", case("two", "needs Chromium or Firefox"))
        with self.assertRaisesRegex(SystemExit, "No tests for chromium"):
            self.run_script("chromium", "")

    def test_one_name_with_two_markers_is_a_failure(self):
        source = case("same", "needs Chromium") + case("same", "needs any browser")
        with self.assertRaisesRegex(SystemExit, "same.*two markers"):
            self.run_script("firefox", source)

    def test_a_failure_does_not_hide_the_other_tests(self):
        """One run of CI names every test that fails, over all packages."""
        ran = []

        def cargo(command, **_):
            package = command[command.index("-p") + 1]
            if "--list" in command:
                return subprocess.CompletedProcess(command, 0, stdout="two: test\n")
            ran.append(command)
            if package == "first":
                return subprocess.CompletedProcess(command, 101, stdout="test two ... FAILED\n")
            return subprocess.CompletedProcess(command, 0, stdout="test two ... ok\n")

        with tempfile.TemporaryDirectory() as folder:
            packages = []
            for name in ("first", "second"):
                tests = Path(folder) / name / "tests"
                tests.mkdir(parents=True)
                (tests / "all.rs").write_text(
                    case("two", "needs Chromium or Firefox"), encoding="utf-8"
                )
                packages.append({"name": name, "manifest_path": f"{folder}/{name}/Cargo.toml"})
            for browser in ("chromium", "firefox"):
                ran.clear()
                with (
                    mock.patch.dict(check.os.environ),
                    mock.patch.object(check, "packages", return_value=packages),
                    mock.patch.object(check.subprocess, "run", side_effect=cargo),
                    contextlib.redirect_stdout(io.StringIO()),
                    self.assertRaisesRegex(SystemExit, "Failed in " + browser + ": first$"),
                ):
                    check.main(["--browser", browser])
                self.assertEqual(len(ran), 2, "the second package ran too")
                for command in ran:
                    self.assertLess(command.index("--no-fail-fast"), command.index("--"))

    def test_an_unknown_browser_is_a_failure(self):
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            self.run_script("netscape", self.ALL)


if __name__ == "__main__":
    unittest.main()
