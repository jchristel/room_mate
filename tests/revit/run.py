#!/usr/bin/env python3
"""Runs the Revit tests: the Gherkin files in `features` (and `local`) against a live Revit session.

    python3 tests/revit/run.py --list                 what there is
    python3 tests/revit/run.py --check                every step has one definition; no Revit needed
    python3 tests/revit/run.py                        everything
    python3 tests/revit/run.py --tag rls --tag update scenarios carrying either tag
    python3 tests/revit/run.py features/face_lines.feature

Each feature file gets a Revit session and a server of its own. See README.md."""

import argparse
import datetime
import json
import subprocess
import sys
import tempfile
import time
import traceback
from pathlib import Path
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
sys.path.insert(0, str(HERE))

from rvtest import gherkin, registry  # noqa: E402
from rvtest.server import Server  # noqa: E402
from rvtest.session import Session  # noqa: E402


def load_steps():
    for folder in (HERE / "steps", HERE / "local"):
        for path in sorted(folder.glob("*.py")):
            if path.stem != "__init__":
                __import__("{}.{}".format(folder.name, path.stem))


def features(paths, tags):
    paths = [Path(p) for p in paths] or sorted((HERE / "features").glob("*.feature")) + sorted(
        (HERE / "local").glob("*.feature"))
    chosen = []
    for path in paths:
        if not path.exists():
            path = HERE / path
        feature = gherkin.parse(path.read_text(encoding="utf-8"), str(path))
        if tags:
            feature.scenarios = [s for s in feature.scenarios if set(tags) & set(s.tags)]
        if feature.scenarios:
            chosen.append(feature)
    return chosen


def check(chosen):
    bad = []
    for feature in chosen:
        for item in feature.background + [s for scenario in feature.scenarios for s in scenario.steps]:
            try:
                registry.find(item.text)
            except ValueError as e:
                bad.append("{}:{}: {}".format(feature.path, item.line, e))
    return bad


def model_of(feature):
    named = [t[len("model:"):] for t in feature.tags if t.startswith("model:")]
    return named[0] if named else "house"


def run_steps(context, steps):
    """None when they all passed, else `(step, why)` of the first that did not."""
    for item in steps:
        function, arguments = registry.find(item.text)
        try:
            function(context, *arguments)
        except AssertionError as e:
            return item, "expected otherwise: {}".format(e)
        except Exception as e:
            context.console.write(traceback.format_exc())
            return item, "{}: {}".format(type(e).__name__, e)
    return None


def run_feature(feature, config, out, results):
    model = config["models"][model_of(feature)]
    work = Path(tempfile.mkdtemp(prefix="rmtest-"))
    fixtures = Path(model.get("fixtures") or HERE / "fixtures").expanduser()
    session, server = Session(config, REPO), None
    with open(out / (Path(feature.path).stem + ".console.log"), "w", encoding="utf-8") as console:
        session.console, session.work = console, work
        broken = None
        started = False
        try:
            server = Server(REPO, work, fixtures, model["server_project"], config["port"], config["server_host"])
            session.copy_add_in(model.get("duhast_src"))
            session.start(model, server.url)
            started = True
            context = SimpleNamespace(server=server, revit=session, console=console, queued=[], refused=[],
                                      export_levels=model.get("export_levels"))
            broken = run_steps(context, feature.background)
        except Exception as e:
            console.write(traceback.format_exc())
            broken = None, "the session could not be set up: {}".format(e)
        try:
            for scenario in feature.scenarios:
                began = time.time()
                if broken:
                    failed, why = broken[0], "setup: " + broken[1]
                else:
                    context.queued, context.refused = [], []
                    outcome = run_steps(context, scenario.steps)
                    failed, why = outcome or (None, None)
                result = {"feature": feature.name, "scenario": scenario.name, "passed": why is None,
                          "step": failed.text if failed else None, "why": why, "seconds": round(time.time() - began)}
                results.append(result)
                print("{} {} - {}{}".format("PASS" if result["passed"] else "FAIL", feature.name, scenario.name,
                                            "" if result["passed"] else "\n     {}\n     {}".format(result["step"], why)),
                      flush=True)
        finally:
            if started:
                session.end()
            if server:
                server.stop()
    return session.versions


def report(out, results, versions):
    passed = sum(1 for r in results if r["passed"])
    commit = subprocess.run(["git", "-C", str(REPO), "describe", "--always", "--dirty"], capture_output=True,
                            text=True).stdout.strip()
    lines = ["# Revit tests, {}".format(out.name), "", "{} of {} passed. room_mate {}.".format(passed, len(results), commit), ""]
    for model, found in versions.items():
        lines.append("- {}: {}".format(model, ", ".join("{} `{}`".format(k, v) for k, v in sorted(found.items()))))
    lines += ["", "| Result | Feature | Scenario | s |", "|---|---|---|---|"]
    lines += ["| {} | {} | {} | {} |".format("pass" if r["passed"] else "**FAIL**", r["feature"], r["scenario"], r["seconds"])
              for r in results]
    for r in results:
        if not r["passed"]:
            lines += ["", "## {} - {}".format(r["feature"], r["scenario"]), "", "Step: {}".format(r["step"]), "", "```",
                      r["why"], "```"]
    (out / "report.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    (out / "results.json").write_text(json.dumps(results, indent=1), encoding="utf-8")
    return passed


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("files", nargs="*")
    parser.add_argument("--tag", action="append", default=[])
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    load_steps()
    chosen = features(args.files, args.tag)
    if args.list:
        for feature in chosen:
            print("{}  ({})".format(feature.name, Path(feature.path).relative_to(HERE)))
            for scenario in feature.scenarios:
                print("    {}  {}".format(scenario.name, " ".join("@" + t for t in scenario.tags)))
        return 0
    bad = check(chosen)
    if bad or args.check or not chosen:
        print("\n".join(bad) if bad else "{} scenarios, every step defined".format(sum(len(f.scenarios) for f in chosen)))
        return 1 if bad or not chosen else 0
    config = json.loads((HERE / "config.local.json").read_text(encoding="utf-8"))
    subprocess.run(["cargo", "build", "-q"], cwd=str(REPO), check=True)
    out = HERE / "results" / datetime.datetime.now().strftime("%Y-%m-%d_%H%M%S")
    out.mkdir(parents=True)
    results, versions = [], {}
    for feature in chosen:
        versions[model_of(feature)] = run_feature(feature, config, out, results) or versions.get(model_of(feature), {})
        report(out, results, versions)
    passed = report(out, results, versions)
    print("\n{} of {} passed. {}".format(passed, len(results), out / "report.md"))
    return 0 if passed == len(results) else 1


if __name__ == "__main__":
    sys.exit(main())
