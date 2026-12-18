"""Exercise each hard threshold without a Rust build."""
import io
from contextlib import redirect_stdout
import unittest

from coverage_gate import enforce, evaluate


def stats(covered, count):
    return {"covered": covered, "count": count}


def export(**totals):
    return {"totals": totals, "files": [{"filename": "sample.rs", "summary": totals.copy()}]}


def measure(*, functions=100, lines=95, branches=95, both=95, size=100):
    native = export(functions=stats(functions, size), lines=stats(lines, size))
    nightly = export(branches=stats(2 * branches, 2 * size))
    # Include repeated source spans with opposite outcomes, like two generic
    # instantiations. The single-sided spans still belong in the denominator.
    def hit(i, yes, no):
        return [i, 2, i, 6, yes, no, 0, 0, 4]
    nightly["files"][0]["branches"] = (
        [hit(i + 1, 1, 0) for i in range(size)] +
        [hit(i + 1, 0, 1) for i in range(both)]
    )
    return native, nightly


class CoverageGate(unittest.TestCase):
    def test_exact_boundary_and_duplicate_spans(self):
        metrics, files = evaluate(*measure())
        with redirect_stdout(io.StringIO()):
            enforce(metrics)
        self.assertEqual(metrics["conditions"]["count"], 100)
        self.assertEqual(metrics["conditions"]["covered"], 95)
        gaps = next(iter(files.values()))["conditions"]["gaps"]
        self.assertEqual(len(gaps), 5)
        self.assertEqual(gaps[0]["missing"], ["false"])

    def test_each_metric_fails_independently(self):
        for option, name, value in [("functions", "functions", 99), ("lines", "lines", 94),
                                    ("branches", "branches", 94), ("both", "conditions", 94)]:
            with self.subTest(metric=name):
                metrics, _ = evaluate(*measure(**{option: value}))
                with redirect_stdout(io.StringIO()), self.assertRaisesRegex(SystemExit, name):
                    enforce(metrics)
                self.assertEqual([k for k, m in metrics.items() if not m["passed"]], [name])

    def test_percentage_that_rounds_up_is_still_below_threshold(self):
        native, nightly = measure()
        for row in (native["totals"], native["files"][0]["summary"]):
            row["functions"] = stats(99999, 100000)
            row["lines"] = stats(94999, 100000)
        metrics, _ = evaluate(native, nightly)
        self.assertFalse(metrics["functions"]["passed"])
        self.assertFalse(metrics["lines"]["passed"])

    def test_unreached_sites_and_missing_data_cannot_pass(self):
        native, nightly = measure(functions=1, lines=1, branches=0, both=0, size=1)
        row = nightly["files"][0]
        row["branches"] = [[1, 1, 1, 3, 0, 0, 0, 0, 4]]
        metrics, files = evaluate(native, nightly)
        self.assertFalse(metrics["conditions"]["passed"])
        self.assertEqual(next(iter(files.values()))["conditions"]["gaps"][0]["missing"],
                         ["false", "true"])
        row["branches"] = []
        with self.assertRaises(ValueError):
            evaluate(native, nightly)
        metrics, _ = evaluate(*measure(functions=0, lines=0, branches=0, both=0, size=0))
        self.assertTrue(all(not m["passed"] for m in metrics.values()))
        with redirect_stdout(io.StringIO()), self.assertRaises(SystemExit):
            enforce(metrics)

    def test_file_totals_and_scope_are_verified(self):
        native, nightly = measure()
        nightly["totals"]["branches"] = stats(190, 201)
        with self.assertRaises(ValueError):
            evaluate(native, nightly)
        native, nightly = measure()
        nightly["files"][0]["filename"] = "other.rs"
        with self.assertRaises(ValueError):
            evaluate(native, nightly)

    def test_a_partial_branch_export_fails_closed(self):
        native, nightly = measure()
        nightly["files"][0]["branches"] = [[1, 1, 1, 3, 1, 1, 0, 0, 4]]
        with self.assertRaises(ValueError):
            evaluate(native, nightly)


if __name__ == "__main__":
    unittest.main()
