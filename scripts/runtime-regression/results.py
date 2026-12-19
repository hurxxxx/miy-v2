from collections import Counter


EXPECTED = {"runtime": 53, "operations": 5, "cli": 7, "auth": 10, "accounts": 12,
            "permissions": 29, "delegation": 10, "boundary": 20, "migration": 3, "frames": 19}


def summarize(rows):
    """CI can publish this summary without copying raw HTTP or database evidence."""
    counts = Counter()
    last_passed = {}
    failures = []
    for row in rows:
        evidence = row["evidence"]
        suite = evidence.get("suite", "runtime")
        counts[suite] += 1
        if row["status"] == "PASS":
            last_passed[suite] = row["test"]
            continue
        failure = {"suite": suite, "test": row["test"]}
        if evidence.get("stopped"):
            if suite in last_passed:
                failure["lastPassed"] = last_passed[suite]
            for key in ("checkNumber", "reason"):
                if key in evidence:
                    failure[key] = evidence[key]
        failures.append(failure)
    mismatches = {suite: {"expected": EXPECTED.get(suite, 0), "actual": counts[suite]}
                  for suite in sorted(EXPECTED.keys() | counts.keys())
                  if EXPECTED.get(suite, 0) != counts[suite]}
    return {"observations": len(rows), "suites": dict(counts),
            "failedChecks": failures, "countMismatches": mismatches}
