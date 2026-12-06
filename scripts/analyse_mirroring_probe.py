#!/usr/bin/env python3
"""Read `room-mirroring-probe.json` (from `probe_mirroring.py`) and say which operation, if any, reproduces each
original: its axes, its nested parts, its room calculation point and its room.

    python scripts/analyse_mirroring_probe.py [path-to-probe.json]

Judgements live here, not in the probe, so they can be re-run and argued with.
"""

import json
import os
import sys

NEAR_MM = 5.0
NEAR_AXIS = 0.01
FLAGS = ("Mirrored", "HandFlipped", "FacingFlipped")


def close(a, b, tolerance):
    if a is None or b is None:
        return a is None and b is None
    return len(a) == len(b) and all(abs(x - y) <= tolerance for x, y in zip(a, b))


def differences(original, copy):
    """What of the original the copy does not reproduce, as a list of names. Height is left out of the calculation
    point: a floor hosted original stands on the finish, and the copy on the level."""
    out = []
    if not all(close(original.get(k), copy.get(k), NEAR_AXIS) for k in ("basis_x", "basis_y", "basis_z")):
        out.append("axes")
    nested_o, nested_c = original.get("nested") or [], copy.get("nested") or []
    if len(nested_o) != len(nested_c) or not all(close(a["offset_mm"], b["offset_mm"], NEAR_MM) for a, b in zip(nested_o, nested_c)):
        out.append("nested parts")
    point_o, point_c = original.get("calculation_point_mm"), copy.get("calculation_point_mm")
    if not close(point_o and point_o[:2], point_c and point_c[:2], NEAR_MM):
        out.append("calculation point")
    if original.get("room") != copy.get("room"):
        out.append("room ({} not {})".format(copy.get("room"), original.get("room")))
    return out


def flags(state):
    return "+".join(n for n in FLAGS if (state or {}).get(n)) or "none"


def census(report):
    records = [r for r in report["census"] if not r["is_component"]]
    print("== A. {} FF&E hosts in the model ==".format(len(records)))
    counts = {}
    for record in records:
        counts[flags(record)] = counts.get(flags(record), 0) + 1
    for key in sorted(counts, key=lambda k: -counts[k]):
        print("  {:5d}  flags: {}".format(counts[key], key))


def trials(report):
    part = report["trials"]
    if "skipped" in part:
        print("== B. skipped: {} ==".format(part["skipped"]))
        return
    print("== B. Trials in room {}: {} hosts ==".format(part["room"], len(part["hosts"])))
    reproduced = {}
    for row in part["hosts"]:
        original = row["original"]
        print()
        print("  {} {}  flags: {}  room: {}  calculation point: {}".format(
            original["id"], original["family"], flags(original["flip"]), original["room"],
            "yes" if original.get("calculation_point_mm") else "no"))
        if "skipped" in row:
            print("      skipped: {}".format(row["skipped"]))
            continue
        matches = []
        for entry in row["trials"]:
            if "error" in entry:
                print("      {:12s} not possible: {}".format(entry["variant"], entry["error"]))
                continue
            before = differences(original, entry["as_placed"])
            after = differences(original, entry["with_parameters"])
            print("      {:12s} {}".format(entry["variant"], "same" if not before else "differs: " + ", ".join(before)))
            if entry["parameters_changed"]:
                print("      {:12s} {}  ({} parameter(s) copied: {})".format(
                    "  + params", "same" if not after else "differs: " + ", ".join(after),
                    len(entry["parameters_changed"]), ", ".join(entry["parameters_changed"])))
            if not before:
                matches.append(entry["variant"])
            elif not after:
                matches.append(entry["variant"] + " + params")
        print("      reproduced by: {}".format(", ".join(matches) or "NOTHING tried"))
        key = "flags {} -> {}".format(flags(original["flip"]), matches[0] if matches else "nothing")
        reproduced[key] = reproduced.get(key, 0) + 1
    print()
    print("  First variant that reproduces, by the original's flags:")
    for key in sorted(reproduced):
        print("  {:5d}  {}".format(reproduced[key], key))
    if all(flags(r["original"]["flip"]) == "none" for r in part["hosts"]):
        print("  No host in this room has a flag set: check these are the originals, not a populate task's copies.")


def main(path):
    with open(path, "rb") as handle:
        report = json.loads(handle.read().decode("utf-8"))
    print("{} (Revit {})".format(report["document"], report["revit_version"]))
    print("duHast: {}".format(report["duhast_path"]))
    census(report)
    trials(report)


if __name__ == "__main__":
    here = os.path.dirname(os.path.abspath(__file__))
    main(sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, "fixtures", "room-mirroring-probe.json"))
