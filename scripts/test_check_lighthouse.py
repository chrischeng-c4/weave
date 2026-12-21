#!/usr/bin/env python3
"""Tests of the parts of check-lighthouse.py that need no browser."""
import contextlib
import importlib.util
import io
import json
import os
import signal
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

SPEC = importlib.util.spec_from_file_location(
    "check_lighthouse", Path(__file__).with_name("check-lighthouse.py")
)
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)


def request(url, mime, kind, size, status=200):
    return {
        "url": url,
        "mimeType": mime,
        "resourceType": kind,
        "resourceSize": size,
        "transferSize": size // 2,
        "statusCode": status,
    }


def report(**change):
    base = {
        "categories": {
            "performance": {"score": 0.57, "auditRefs": []},
            "accessibility": {
                "score": 0.92,
                "auditRefs": [
                    {"id": "color-contrast", "weight": 7},
                    {"id": "label", "weight": 7},
                    {"id": "manual-check", "weight": 0},
                ],
            },
            "best-practices": {"score": 1, "auditRefs": []},
            "seo": {"score": 1, "auditRefs": []},
        },
        "audits": {
            "color-contrast": {"score": 0},
            "label": {"score": 1},
            "manual-check": {"score": 0},
            "network-requests": {
                "details": {
                    "items": [
                        request("http://h/", "text/html", "Document", 900),
                        request("http://h/a.js", "text/javascript", "Script", 1000),
                        request("http://h/b.js", "application/javascript", "Other", 24),
                        request("http://h/a.wasm", "application/wasm", "Fetch", 5000),
                        request("http://h/a.css", "text/css", "Stylesheet", 300),
                        request("data:text/css,a", "text/css", "Stylesheet", 7),
                    ]
                }
            },
        },
    }
    base.update(change)
    return base


LIMITS = {
    "accessibility": 92,
    "best-practices": 100,
    "seo": 100,
    "js": 1024,
    "wasm": 5000,
    "css": 300,
}


class ReadReport(unittest.TestCase):
    def test_scores_are_whole_numbers_to_100(self):
        self.assertEqual(
            check.read_report(report())["scores"],
            {"performance": 57, "accessibility": 92, "best-practices": 100, "seo": 100},
        )

    def test_sizes_are_summed_by_type_and_skip_data_urls(self):
        self.assertEqual(
            check.read_report(report())["sizes"], {"js": 1024, "wasm": 5000, "css": 300}
        )

    def test_failed_audits_are_the_weighted_ones_with_less_than_full_score(self):
        self.assertEqual(
            check.read_report(report())["failed"]["accessibility"], ["color-contrast"]
        )

    def test_a_runtime_error_is_a_failure(self):
        with self.assertRaisesRegex(check.CheckError, "NO_FCP"):
            check.read_report(report(runtimeError={"code": "NO_FCP", "message": "x"}))

    def test_a_missing_score_is_a_failure(self):
        broken = report()
        broken["categories"]["seo"]["score"] = None
        with self.assertRaisesRegex(check.CheckError, "seo"):
            check.read_report(broken)

    def test_a_missing_category_is_a_failure(self):
        broken = report()
        del broken["categories"]["seo"]
        with self.assertRaisesRegex(check.CheckError, "seo"):
            check.read_report(broken)

    def test_a_request_that_failed_is_a_failure(self):
        # A missing file would make the page smaller and pass the size limit.
        broken = report()
        broken["audits"]["network-requests"]["details"]["items"].append(
            request("http://h/gone.js", "text/plain", "Script", 0, status=404)
        )
        with self.assertRaisesRegex(check.CheckError, "gone.js"):
            check.read_report(broken)

    def test_a_missing_icon_does_not_stop_the_measurement(self):
        # It has no size limit. Lighthouse counts it in best practices.
        page = report()
        page["audits"]["network-requests"]["details"]["items"].append(
            request("http://h/favicon.ico", "text/plain", "Other", 0, status=404)
        )
        self.assertEqual(check.read_report(page)["sizes"]["js"], 1024)

    def test_a_missing_wasm_file_with_an_html_answer_is_a_failure(self):
        # A 404 page is `text/html`, so the type does not tell what was asked for.
        broken = report()
        broken["audits"]["network-requests"]["details"]["items"].append(
            request("http://h/gone.wasm", "text/html", "Fetch", 90, status=404)
        )
        with self.assertRaisesRegex(check.CheckError, "gone.wasm"):
            check.read_report(broken)

    def test_a_redirected_page_is_a_failure(self):
        broken = report(requestedUrl="http://h/a", finalDisplayedUrl="http://h/b")
        with self.assertRaisesRegex(check.CheckError, "http://h/b"):
            check.read_report(broken)

    def test_a_missing_performance_score_is_not_a_failure(self):
        page = report()
        page["categories"]["performance"]["score"] = None
        result = check.read_report(page)
        self.assertIsNone(result["scores"]["performance"])
        self.assertEqual(check.evaluate([result], LIMITS), [])
        self.assertIn("| n/a |", check.row("guide", "/", [result], []))

    def test_a_request_that_the_network_lost_is_a_failure(self):
        # Seen with Lighthouse 13.9.1: a closed connection and a refused one
        # are -1, with no MIME type and no byte.
        for status in (-1, 0):
            broken = report()
            broken["audits"]["network-requests"]["details"]["items"].append(
                request("http://h/lost.wasm", "", "Fetch", 0, status=status)
            )
            with self.assertRaisesRegex(check.CheckError, "lost.wasm"):
                check.read_report(broken)

    def test_no_requests_is_a_failure(self):
        broken = report()
        broken["audits"]["network-requests"] = {"details": {"items": []}}
        with self.assertRaisesRegex(check.CheckError, "request"):
            check.read_report(broken)


class Evaluate(unittest.TestCase):
    def test_values_at_the_limits_pass(self):
        self.assertEqual(check.evaluate([check.read_report(report())], LIMITS), [])

    def test_a_lower_score_fails_and_names_the_audit(self):
        problems = check.evaluate(
            [check.read_report(report())], {**LIMITS, "accessibility": 93}
        )
        self.assertEqual(len(problems), 1)
        self.assertIn("accessibility 92 < 93", problems[0])
        self.assertIn("color-contrast", problems[0])

    def test_a_larger_size_fails(self):
        problems = check.evaluate([check.read_report(report())], {**LIMITS, "wasm": 4999})
        self.assertEqual(problems, ["wasm 5000 bytes > 4999"])

    def test_the_performance_score_has_no_limit(self):
        result = check.read_report(report())
        result["scores"]["performance"] = 0
        self.assertEqual(check.evaluate([result], LIMITS), [])

    def test_a_missing_limit_fails(self):
        limits = dict(LIMITS)
        del limits["css"]
        self.assertEqual(
            check.evaluate([check.read_report(report())], limits), ["no limit for css"]
        )

    def test_the_worst_run_counts(self):
        good = check.read_report(report())
        bad = check.read_report(report())
        bad["scores"]["seo"] = 90
        self.assertEqual(len(check.evaluate([good, bad], LIMITS)), 1)


class NewLimits(unittest.TestCase):
    def test_scores_take_the_lowest_and_sizes_get_a_margin(self):
        first = check.read_report(report())
        second = check.read_report(report())
        second["scores"]["accessibility"] = 90
        second["sizes"] = {"js": 2000, "wasm": 0, "css": 1024}
        first["sizes"] = {"js": 1024, "wasm": 0, "css": 300}
        self.assertEqual(
            check.limits_from([first, second]),
            {
                "accessibility": 90,
                "best-practices": 100,
                "seo": 100,
                # 2000 + 10 % = 2200, rounded up to a whole KiB.
                "js": 3072,
                "wasm": 0,
                # 1024 + 10 % = 1126.4
                "css": 2048,
            },
        )


@contextlib.contextmanager
def serving():
    yield "http://h"


def run_main(limits, *args, measure=None, servers=serving, work_dir=True, works=None):
    """Run `main` without a build, a server or a browser.

    Returns the exit status, the text of the limits file, the summary and the
    output paths that `measure` got.
    """
    outputs = []

    def measured(_binary, _url, output):
        outputs.append(output)
        if measure:
            return measure(_url)
        return check.read_report(report())

    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve()
        (root / "limits.json").write_text(json.dumps(limits))
        summary = root / "summary.md"
        with (
            mock.patch.multiple(
                check,
                ROOT=root,
                LIMITS=root / "limits.json",
                install=lambda work: (works is None or works.append(work)) and None,
                target_dir=lambda: root,
                build=lambda *_: None,
                app_server=lambda app, *_: servers(),
                file_server=lambda *_: serving(),
                measure=measured,
            ),
            mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": str(summary)}),
            mock.patch.object(
                sys, "argv",
                ["check", *(["--work-dir", str(root)] if work_dir else []), *args],
            ),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            status = check.main()
        return (
            status,
            (root / "limits.json").read_text(),
            summary.read_text() if summary.is_file() else "",
            outputs,
        )


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


class Command(unittest.TestCase):
    def test_the_command_is_headless_and_asks_for_json(self):
        command = check.command("lighthouse", "http://127.0.0.1:1/", "/tmp/r.json")
        self.assertEqual(command[:2], ["lighthouse", "http://127.0.0.1:1/"])
        self.assertIn("--output=json", command)
        self.assertIn("--output-path=/tmp/r.json", command)
        self.assertIn("--no-enable-error-reporting", command)
        self.assertTrue(any("--headless" in part for part in command))


class FakeLighthouse:
    """`measure` with a program in the place of Lighthouse."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name).resolve()

    def measure(self, program, *args):
        def command(_binary, _url, output):
            return [sys.executable, "-I", "-c", program, str(output), *map(str, args)]

        with mock.patch.object(check, "command", command):
            return check.measure("lighthouse", "http://h/", self.folder / "r.json")


class Measure(FakeLighthouse, unittest.TestCase):
    def write(self, text):
        return self.measure(
            "import sys; open(sys.argv[1], 'w').write(sys.argv[2])", text
        )

    def test_a_cut_report_is_a_failure_of_the_page(self):
        with self.assertRaisesRegex(check.CheckError, "report"):
            self.write('{"categories": ')

    def test_a_report_without_audits_is_a_failure_of_the_page(self):
        broken = report()
        del broken["audits"]
        with self.assertRaisesRegex(check.CheckError, "audits"):
            self.write(json.dumps(broken))

    def test_a_request_without_a_url_is_a_failure_of_the_page(self):
        broken = report()
        del broken["audits"]["network-requests"]["details"]["items"][0]["url"]
        with self.assertRaisesRegex(check.CheckError, "url"):
            self.write(json.dumps(broken))


class Timeout(FakeLighthouse, unittest.TestCase):
    def test_a_run_that_does_not_end_leaves_no_process_and_no_profile(self):
        # As chrome-launcher does: a browser in its own process group, with a
        # temporary profile.
        program = """
import subprocess, sys, time
profile = sys.argv[2]
child = subprocess.Popen(
    [sys.executable, "-I", "-c", "import time; time.sleep(30)",
     "--user-data-dir=" + profile],
    start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
open(sys.argv[3], "w").write(str(child.pid))
time.sleep(30)
"""
        profile = self.folder / "lighthouse.abc123"
        profile.mkdir()
        pid_file = self.folder / "pid"
        with mock.patch.object(check, "TIMEOUT", 2):
            with self.assertRaisesRegex(check.CheckError, "did not end"):
                self.measure(program, profile, pid_file)
        browser = int(pid_file.read_text())
        deadline = time.monotonic() + 5
        while alive(browser) and time.monotonic() < deadline:
            time.sleep(0.05)
        running = alive(browser)
        if running:
            os.kill(browser, signal.SIGKILL)
        self.assertFalse(running, "the browser still runs")
        self.assertFalse(profile.exists(), "the profile is still there")


@unittest.skipUnless(os.name == "posix", "the fake server is a shell script")
class Server(unittest.TestCase):
    """`app_server` with a shell script in the place of the server."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name).resolve()

    def server(self, script):
        binary = self.folder / "release" / "app"
        binary.parent.mkdir()
        binary.write_text("#!/bin/sh\n" + script)
        binary.chmod(0o755)
        # A check that fails must not leave the server running.
        self.addCleanup(self.stop)
        return check.app_server("app", self.folder, self.folder)

    def stop(self):
        pid = self.folder / "pid"
        if pid.is_file() and alive(int(pid.read_text())):
            os.kill(int(pid.read_text()), signal.SIGKILL)

    def test_a_server_that_ignores_the_stop_is_killed(self):
        script = f"""echo $$ > '{self.folder}/pid'
trap '' TERM
echo 'weave: listening on http://127.0.0.1:1' >&2
while :; do sleep 1; done
"""
        with mock.patch.object(check, "STOP_TIMEOUT", 1):
            # The error of the block is not replaced by one of the stop.
            with self.assertRaisesRegex(ValueError, "of the block"):
                with self.server(script):
                    raise ValueError("of the block")
        pid = int((self.folder / "pid").read_text())
        self.assertFalse(alive(pid), "the server still runs")

    def test_the_address_is_read_only_from_a_whole_line(self):
        script = """printf 'weave: listening on http://127.0.0.1:1' >&2
sleep 1
printf '234\\n' >&2
exec sleep 30
"""
        with self.server(script) as origin:
            self.assertEqual(origin, "http://127.0.0.1:1234")


class Run(unittest.TestCase):
    def test_new_limits_are_not_written_when_a_page_cannot_be_measured(self):
        def measure(url):
            if url.endswith("/b"):
                raise check.CheckError("no answer")
            return check.read_report(report())

        limits = {"guide": {"/a": {}, "/b": {}}}
        status, text, _, _ = run_main(limits, "--update-limits", measure=measure)
        self.assertEqual(status, 1)
        self.assertEqual(json.loads(text), limits)

    def test_a_server_that_does_not_start_fails_only_its_pages(self):
        @contextlib.contextmanager
        def broken():
            raise check.CheckError("the server did not start")
            yield

        limits = {"guide": {"/a": LIMITS, "/b": LIMITS}, "guide-static": {"/c": LIMITS}}
        status, _, summary, outputs = run_main(limits, servers=broken)
        self.assertEqual(status, 1)
        self.assertEqual(len(outputs), 1)
        for row in ("| guide | `/a` |", "| guide | `/b` |", "| guide-static | `/c` |"):
            self.assertIn(row, summary)
        self.assertEqual(summary.count("the server did not start"), 2)


    def test_each_page_has_its_own_report_files(self):
        limits = {"guide": {"/docs-intro": LIMITS, "/docs/intro": LIMITS}}
        _, _, _, outputs = run_main(limits, "--runs", "2")
        self.assertEqual(len(set(outputs)), 4, outputs)

    def test_the_default_work_folder_is_new_and_private(self):
        works = []
        # The new folders are made inside a folder of this test.
        with tempfile.TemporaryDirectory() as folder:
            with mock.patch.object(tempfile, "tempdir", str(Path(folder).resolve())):
                for _ in range(2):
                    run_main({}, work_dir=False, works=works)
            self.assertNotEqual(works[0], works[1])
            self.assertEqual(works[0].parent, Path(folder).resolve())
            self.assertEqual(works[0].stat().st_mode & 0o077, 0)

    def test_skip_build_needs_the_folder_of_the_build(self):
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            run_main({}, "--skip-build", work_dir=False)


if __name__ == "__main__":
    unittest.main()
