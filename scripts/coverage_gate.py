"""Check LLVM totals and score unique native source conditions."""
from pathlib import Path

MINIMUM = {"functions": 100, "lines": 95, "branches": 95, "conditions": 95}


def counts(summary, name):
    row = summary[name]
    covered, count = row["covered"], row["count"]
    if type(count) is not int or type(covered) is not int or not 0 <= covered <= count:
        raise ValueError(f"Invalid {name} totals: {row}")
    return covered, count


def measured_files(data, metrics):
    files = {Path(row["filename"]).resolve(): row for row in data["files"]}
    if len(files) != len(data["files"]):
        raise ValueError("Duplicate LLVM files")
    for metric in metrics:
        total = counts(data["totals"], metric)
        pairs = [counts(f["summary"], metric) for f in files.values()]
        if (sum(c for c, _ in pairs), sum(n for _, n in pairs)) != total:
            raise ValueError(f"File counts disagree with the raw LLVM total for {metric}")
    return files


def conditions(file):
    # A generic function may emit a record for every instantiation. Only
    # combine true/false observations at the same span in the same file.
    sites = {}
    observations = 0
    for branch in file["branches"]:
        if (len(branch) < 9 or branch[8] != 4 or any(type(x) is not int for x in branch[:6])
                or min(branch[:4]) < 1 or branch[:2] >= branch[2:4] or min(branch[4:6]) < 0):
            raise ValueError(f"Invalid LLVM branch record in {file['filename']}")
        location = tuple(branch[:4])
        hit = sites.setdefault(location, set())
        if branch[4]:
            hit.add("true")
            observations += 1
        if branch[5]:
            hit.add("false")
            observations += 1
    # Each record carries at most two outcomes. Repeated instantiations can
    # make the raw export larger than LLVM's summary, never smaller.
    covered, count = counts(file["summary"], "branches")
    if bool(sites) != bool(count) or count > len(file["branches"]) * 2 or covered > observations:
        raise ValueError(f"Missing or inconsistent branch records in {file['filename']}")
    gaps = [{"span": span, "missing": sorted({"true", "false"} - hit)}
            for span, hit in sorted(sites.items()) if len(hit) < 2]
    return {"covered": len(sites) - len(gaps), "count": len(sites), "gaps": gaps}


def evaluate(native, instrumented):
    stable = measured_files(native, ("functions", "lines"))
    nightly = measured_files(instrumented, ("branches",))
    if stable.keys() != nightly.keys():
        diff = sorted(str(path) for path in stable.keys() ^ nightly.keys())
        raise ValueError(f"Stable and branch builds measured different files: {diff}")

    details = {}
    for path, file in stable.items():
        details[path] = {
            "functions": file["summary"]["functions"],
            "branches": nightly[path]["summary"]["branches"],
            "conditions": conditions(nightly[path]),
        }
    totals = {
        "functions": native["totals"]["functions"],
        "lines": native["totals"]["lines"],
        "branches": instrumented["totals"]["branches"],
        "conditions": {key: sum(row["conditions"][key] for row in details.values())
                       for key in ("count", "covered")},
    }
    metrics = {}
    for name, minimum in MINIMUM.items():
        covered, count = counts(totals, name)
        # Compare counts, never the rounded percentage or the LLVM display field.
        passed = count > 0 and covered * 100 >= minimum * count
        metrics[name] = dict(covered=covered, count=count, minimum=minimum, passed=passed)
    return metrics, details


def enforce(metrics, summary=None):
    rows = ["| Native coverage | Covered | Minimum | Result |", "|---|---:|---:|---|"]
    failures = []
    for name in MINIMUM:
        m = metrics[name]
        value = "unmeasured"
        if m["count"]:
            value = f"{m['covered']}/{m['count']} ({m['covered'] / m['count']:.2%})"
        if not m["passed"]:
            failures.append(name)
        rows.append(f"| {name} | {value} | {m['minimum']}% | {'PASS' if m['passed'] else 'FAIL'} |")
    table = "\n".join(rows)
    print(table, flush=True)
    if summary:
        with open(summary, "a", encoding="utf-8") as out:
            print(table, file=out)
    if failures:
        raise SystemExit("Native coverage gate failed: " + ", ".join(failures))
