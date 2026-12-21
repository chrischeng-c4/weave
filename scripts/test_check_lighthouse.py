#!/usr/bin/env python3
"""Tests of the parts of check-lighthouse.py that need no browser."""
import importlib.util
import unittest
from pathlib import Path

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


class Command(unittest.TestCase):
    def test_the_command_is_headless_and_asks_for_json(self):
        command = check.command("lighthouse", "http://127.0.0.1:1/", "/tmp/r.json")
        self.assertEqual(command[:2], ["lighthouse", "http://127.0.0.1:1/"])
        self.assertIn("--output=json", command)
        self.assertIn("--output-path=/tmp/r.json", command)
        self.assertIn("--no-enable-error-reporting", command)
        self.assertTrue(any("--headless" in part for part in command))


if __name__ == "__main__":
    unittest.main()
