#!/usr/bin/env python3
"""Rename models in a RoomMate store, to take Revit user names off their ids.

A workshared LOCAL file is called `<central>_<user name>`, and older plug-ins pushed under that name, so one
model is stored as `Tower_AR_sam`, `Tower_AR_kim`, ... The current plug-in pushes `Tower_AR`. This moves what is
already stored: snapshots, the store's index, milestone pins and other project settings, blueprints, assignments,
tasks, connections, room layout sheets and tag rules. Several old names given one new name are merged.

**Stop the server first.** Needs Python 3.11 or newer and nothing else.

    python rename_models.py                              # asks about each model, shows the plan, asks to apply
    python rename_models.py --list                       # only show the models there are
    python rename_models.py --user sam --user kim        # every name ending _sam or _kim: show the plan
    python rename_models.py --rename Tower_AR_sam=Tower_AR --apply
    python rename_models.py --restore <backup folder>    # put everything back

On an installed Windows copy the settings are found by themselves; elsewhere name them:

    python rename_models.py --server-settings <server.toml> --project-settings <projects folder>

Nothing is changed without a confirmation or `--apply`, and everything a run touches is copied to a backup
folder first. **A user name is never guessed and applied**: it cannot be told apart from part of a model's name
(`Tower_Phase_2`), so the script only suggests.

An old plug-in that pushes again after this recreates the old name: update every Revit machine first.
"""

import argparse
import json
import os
import re
import shutil
import socket
import sys
import time

try:
    import tomllib
except ImportError:  # pragma: no cover - said to the person, not tested
    sys.exit("This script needs Python 3.11 or newer.")

# the store's manifest lists, and the folder each one's snapshots are in ("" is the model folder: rooms)
KINDS = (("snapshots", ""), ("doors", "doors"), ("windows", "windows"), ("ffe", "ffe"),
         ("spaces", "spaces"), ("ceilings", "ceilings"), ("floors", "floors"))
AUTHORED = ("blueprints", "assignments", "tasks", "sheets", "tagrules", "reports")
NOT_MODELS = ("reference",)
USER_PROPERTIES = ("edited by", "creator", "last changed by")
LIVE_TASKS = ("queued", "in_progress")


class Refused(Exception):
    """Something that must be settled by a person before anything is written."""


# ---------------------------------------------------------------- files

def read(path):
    with open(path, "rb") as handle:
        return handle.read()


def write(path, data):
    """Write beside, then rename, so a run that dies leaves the old file or the new one."""
    temp = path + ".renaming"
    with open(temp, "wb") as handle:
        handle.write(data)
    os.replace(temp, path)


def read_json(path):
    return json.loads(read(path).decode("utf-8"))


def write_json(path, value):
    write(path, json.dumps(value, indent=2, ensure_ascii=False).encode("utf-8"))


def read_toml(path):
    return tomllib.loads(read(path).decode("utf-8"))


def quoted(text):
    """`text` as a JSON string, which is also a TOML basic string."""
    return json.dumps(text, ensure_ascii=False)


def json_files(folder):
    if not os.path.isdir(folder):
        return []
    return sorted(os.path.join(folder, n) for n in os.listdir(folder) if n.endswith(".json"))


# ---------------------------------------------------------------- finding the settings

class Layout:
    def __init__(self, server_settings, project_settings):
        if not os.path.isfile(server_settings):
            raise Refused("No server settings file at %s (see --server-settings)." % server_settings)
        if not os.path.isdir(project_settings):
            raise Refused("No project settings folder at %s (see --project-settings)." % project_settings)
        root = read_toml(server_settings).get("storage", {}).get("root")
        if not root:
            raise Refused("%s has no [storage] root: there is nothing stored to rename." % server_settings)
        self.projects = os.path.abspath(project_settings)
        self.store = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(server_settings)), root))
        if not os.path.isdir(self.store):
            raise Refused("The snapshot store %s does not exist." % self.store)

    def project_ids(self):
        found = {n for n in os.listdir(self.store) if os.path.isfile(os.path.join(self.store, n, "project.toml"))}
        return sorted(found)

    def settings_files(self, project):
        out = []
        for name in sorted(os.listdir(self.projects)):
            path = os.path.join(self.projects, name)
            if name.endswith(".toml") and os.path.isfile(path) and read_toml(path).get("project_id") == project:
                out.append(path)
        return out

    def authored_files(self, project):
        out = []
        for kind in AUTHORED:
            out.extend(json_files(os.path.join(self.projects, kind, project)))
        connections = os.path.join(self.projects, "connections", project + ".json")
        if os.path.isfile(connections):
            out.append(connections)
        return out

    def manifest_path(self, project):
        return os.path.join(self.store, project, "project.toml")

    def stored_models(self, project):
        folder = os.path.join(self.store, project)
        on_disk = {n for n in os.listdir(folder)
                   if os.path.isdir(os.path.join(folder, n)) and n not in NOT_MODELS and not n.startswith(".")}
        return sorted(on_disk | set(read_toml(self.manifest_path(project)).get("models", {})))

    def referenced_names(self, project):
        """Model names the authored data mentions. A sheet pushed alone names a model never stored."""
        found = set()
        pattern = re.compile(r'"(?:model_id|document_title)"\s*:\s*("(?:[^"\\]|\\.)*")')
        for path in self.authored_files(project):
            for match in pattern.finditer(read(path).decode("utf-8")):
                found.add(json.loads(match.group(1)))
        found.discard("")
        return sorted(found)

    def all_names(self, project):
        return sorted(set(self.stored_models(project)) | set(self.referenced_names(project)))


# ---------------------------------------------------------------- guessing (never applied unasked)

def without_extension(name):
    return name[:-4] if name.lower().endswith(".rvt") else name


def splits(name):
    """Every way to read `name` as `<model>_<user>`, the shortest user first. A user name may itself
    hold underscores, so each one is a candidate."""
    stem = without_extension(name)
    return [(stem[:i], stem[i + 1:]) for i in range(len(stem) - 1, 0, -1)
            if stem[i] == "_" and i + 1 < len(stem)]


def users_in_data(layout, project):
    """User names the stored elements themselves mention (`Edited by` and the like), from the newest
    snapshot of each kind. Often empty: `Edited by` is only filled while someone holds the element."""
    found = set()
    for model in layout.stored_models(project):
        for _, sub in KINDS:
            files = json_files(os.path.join(layout.store, project, model, sub))
            if not files:
                continue
            try:
                snapshot = read_json(files[-1])
            except (ValueError, OSError):
                continue
            keys = snapshot.get("property_keys", [])
            wanted = {i for i, k in enumerate(keys) if k.lower() in USER_PROPERTIES}
            if not wanted:
                continue
            for value in snapshot.values():
                if not isinstance(value, list):
                    continue
                for element in value:
                    if not isinstance(element, dict):
                        continue
                    for prop in element.get("properties", []) if isinstance(element.get("properties"), list) else []:
                        if prop[0] in wanted and isinstance(prop[2], str) and prop[2].strip():
                            found.add(prop[2].strip())
    return found


def suggest(name, names, users, chosen):
    """`[(new name, why)]` for one model, best first. `chosen` is what was already decided."""
    out = []

    def add(new, why):
        if new != name and new not in [n for n, _ in out]:
            out.append((new, why))

    known = {u.lower() for u in users}
    for new, user in splits(name):
        if user.lower() in known:
            add(new, "ends in the user name '%s'" % user)
    stem = without_extension(name)
    for new in sorted(set(chosen.values()), key=len, reverse=True):
        if stem.startswith(new + "_"):
            add(new, "begins with a name you already chose")
    for new, user in splits(name):
        if new in names or new in chosen.values():
            add(new, "another model is already called that")
    for new, user in splits(name):
        if any(o != name and without_extension(o).startswith(new + "_") for o in names):
            add(new, "other models start the same way")
    for new, user in splits(name):
        if "." in user:
            add(new, "'%s' looks like a user name" % user)
    for new, user in splits(name):
        add(new, "if '%s' is a user name" % user)
    return out


def ask(layout, project, users, ask_line=input):
    """Go through a project's names one at a time and let the person say what each should be."""
    names = layout.all_names(project)
    candidates = [n for n in names if splits(n)]
    chosen = {}
    if not candidates:
        return chosen
    users = set(users) | users_in_data(layout, project)
    print("\nProject '%s'" % project)
    for name in candidates:
        options = suggest(name, names, users, chosen)[:4]
        print("\n  %s" % name)
        for number, (new, why) in enumerate(options, 1):
            print("    %d) %-40s %s" % (number, new, why))
        answer = ask_line("    number, or type the new name, or Enter to keep as it is: ").strip()
        if not answer:
            continue
        if answer.isdigit():
            if not 1 <= int(answer) <= len(options):
                print("    no such number; kept as it is")
                continue
            new = options[int(answer) - 1][0]
        else:
            new = answer
        if new == name:
            continue
        chosen[name] = new
        # what was taken off is a user name, which helps with this person's other models
        for stripped, user in splits(name):
            if stripped == new:
                users.add(user)
    return chosen


def mapping_for_users(names, users):
    known = {u.lower() for u in users}
    out = {}
    for name in names:
        for new, user in splits(name):
            if user.lower() in known:
                out[name] = new
                break
    return out


# ---------------------------------------------------------------- planning

def check_name(name):
    if not name.strip() or name != name.strip() or re.search(r'[<>:"/\\|?*\x00-\x1f]', name) \
            or name.startswith(".") or name.endswith(".") or name in NOT_MODELS:
        raise Refused("%r cannot be a model name (it is also a folder name)." % name)


def check(layout, project, mapping):
    """Refuse what cannot be done safely, before anything is written."""
    for old, new in mapping.items():
        check_name(new)
        if new in mapping:
            raise Refused("'%s' is renamed to '%s', which is itself being renamed. Name the final one." % (old, new))
    stored = layout.stored_models(project)
    for new in mapping.values():
        # Windows and macOS keep one folder for both spellings, so moving one onto the other loses it
        clash = [n for n in stored if n.lower() == new.lower() and n != new]
        if clash:
            raise Refused("'%s' differs only in capitals from the stored model '%s'." % (new, clash[0]))
    manifest = read_toml(layout.manifest_path(project)).get("models", {})
    for new in sorted(set(mapping.values())):
        group = [o for o, n in mapping.items() if n == new and o in stored] + ([new] if new in stored else [])
        phases = {m: manifest.get(m, {}).get("phase") for m in group}
        if len({p for p in phases.values() if p}) > 1:
            raise Refused("Cannot merge into '%s': the models are in different phases (%s)."
                          % (new, ", ".join("%s: %s" % kv for kv in sorted(phases.items()))))
        for _, sub in KINDS:
            seen = {}
            for model in group:
                for path in json_files(os.path.join(layout.store, project, model, sub)):
                    file_name = os.path.basename(path)
                    if file_name in seen and retarget(read(path), model, new) != \
                            retarget(read(seen[file_name][1]), seen[file_name][0], new):
                        raise Refused("Cannot merge into '%s': '%s' and '%s' both hold a different %s snapshot "
                                      "%s." % (new, seen[file_name][0], model, sub or "rooms", file_name))
                    seen[file_name] = (model, path)
    for path in layout.settings_files(project):
        read_toml(path)


def describe(layout, project, mapping):
    lines = []
    stored = layout.stored_models(project)
    for new in sorted(set(mapping.values())):
        olds = sorted(o for o, n in mapping.items() if n == new)
        merging = len(olds) > 1 or new in stored
        lines.append("  %s  ->  %s%s" % (", ".join(olds), new, "   (MERGED)" if merging else ""))
        for old in olds:
            folder = os.path.join(layout.store, project, old)
            counts = ["%d %s" % (len(json_files(os.path.join(folder, sub))), key if sub else "rooms")
                      for key, sub in KINDS if json_files(os.path.join(folder, sub))]
            lines.append("      %s: %s" % (old, ", ".join(counts) if counts else "no snapshots"))
    mentions = 0
    for path in layout.authored_files(project) + layout.settings_files(project):
        text = read(path).decode("utf-8")
        if any(quoted(old) in text for old in mapping):
            mentions += 1
    lines.append("  %d settings and authored file(s) name these models" % mentions)
    return "\n".join(lines)


# ---------------------------------------------------------------- applying

def retarget(data, old, new):
    """A snapshot's bytes with the model block of its header renamed. Only that block: it is the one
    place a snapshot names its model, and the elements below it are left byte for byte."""
    block = re.search(rb'"model"\s*:\s*\{(?:[^{}"]|"(?:[^"\\]|\\.)*")*\}', data)
    if block is None:
        raise Refused("A snapshot of '%s' has no model block." % old)
    renamed = re.sub(rb'("(?:id|name)"\s*:\s*)' + re.escape(quoted(old).encode("utf-8")),
                     lambda m: m.group(1) + quoted(new).encode("utf-8"), block.group(0))
    return data[:block.start()] + renamed + data[block.end():]


def move_snapshots(layout, project, mapping, notes):
    base = os.path.join(layout.store, project)
    for old, new in sorted(mapping.items()):
        source = os.path.join(base, old)
        if not os.path.isdir(source):
            continue
        for folder, _, files in os.walk(source):
            relative = os.path.relpath(folder, source)
            target = os.path.normpath(os.path.join(base, new, relative))
            os.makedirs(target, exist_ok=True)
            waiting = os.path.basename(folder) == "pending"
            for file_name in sorted(files):
                path = os.path.join(folder, file_name)
                if not file_name.endswith(".json"):
                    continue
                data = retarget(read(path), old, new)
                destination = os.path.join(target, file_name)
                if waiting and os.path.exists(destination):
                    keep_new = os.path.getmtime(path) > os.path.getmtime(destination)
                    notes.append("Two quarantined pushes for '%s' (%s): kept the newer." % (new, relative))
                    if not keep_new:
                        continue
                write(destination, data)
                shutil.copystat(path, destination)
        shutil.rmtree(source)


def toml_value(value):
    if isinstance(value, str):
        return quoted(value)
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, (int, float)):
        return repr(value)
    if isinstance(value, list):
        return "[%s]" % ", ".join(toml_value(v) for v in value)
    raise Refused("The store index holds a value this script does not understand: %r" % (value,))


def rewrite_manifest(layout, project, mapping):
    path = layout.manifest_path(project)
    manifest = read_toml(path)
    old_models = manifest.get("models", {})
    models = {k: dict(v) for k, v in old_models.items() if k not in mapping}
    # oldest first, so the entry that pushed last has the last word on name and placement
    def latest(name):
        return max([i for key, _ in KINDS for i in old_models[name].get(key, [])] or [""])

    for old in sorted((o for o in mapping if o in old_models), key=latest):
        new = mapping[old]
        entry = dict(old_models[old])
        entry["name"] = new if entry.get("name") == old else entry.get("name", new)
        if new not in models:
            models[new] = entry
            continue
        target = models[new]
        newer = max([i for key, _ in KINDS for i in entry.get(key, [])] or [""]) > \
            max([i for key, _ in KINDS for i in target.get(key, [])] or [""])
        merged = dict(target, **entry) if newer else dict(entry, **target)
        for key, _ in KINDS:
            merged[key] = sorted(set(target.get(key, [])) | set(entry.get(key, [])))
        models[new] = merged

    lines = ["%s = %s" % (k, toml_value(v)) for k, v in manifest.items() if not isinstance(v, dict)]
    for name in sorted(models):
        lines += ["", "[models.%s]" % quoted(name)]
        lines += ["%s = %s" % (k, toml_value(v)) for k, v in models[name].items()]
    for table, values in manifest.items():
        if table == "models" or not isinstance(values, dict):
            continue
        lines += ["", "[%s]" % table]
        lines += ["%s = %s" % (quoted(k), toml_value(v)) for k, v in values.items()]
    text = "\n".join(lines) + "\n"
    tomllib.loads(text)
    write(path, text.encode("utf-8"))


def rename_settings(text, mapping, notes, where):
    """A project settings file with the old names replaced, comments and layout kept. A milestone that
    pinned two models now merged would name one model twice, so the newer pin is kept."""
    for old, new in mapping.items():
        for form in (quoted(old), "'%s'" % old):
            text = text.replace(form, quoted(new))
        text = re.sub(r"(?m)^(\s*)%s(\s*=)" % re.escape(old),
                      lambda m: m.group(1) + quoted(new) + m.group(2), text)
    renamed = {quoted(n) for n in mapping.values()}
    lines = text.split("\n")
    kept = {}  # key -> (line index, value), within the current table
    dropped = set()
    for index, line in enumerate(lines):
        if line.lstrip().startswith("["):
            kept = {}
            continue
        match = re.match(r'\s*("(?:[^"\\]|\\.)*")\s*=\s*(.*?)\s*$', line)
        if not match or match.group(1) not in renamed:
            continue
        key, value = match.group(1), match.group(2)
        if key in kept:
            first, first_value = kept[key]
            loser = first if value > first_value else index
            if value > first_value:
                kept[key] = (index, value)
            dropped.add(loser)
            if value != first_value:
                notes.append("%s: two pins for %s in one table, kept the newer." % (where, key))
        else:
            kept[key] = (index, value)
    return "\n".join(line for i, line in enumerate(lines) if i not in dropped)


def rename_references(data, mapping):
    for old, new in mapping.items():
        pattern = rb'("(?:model_id|document_title)"\s*:\s*)' + re.escape(quoted(old).encode("utf-8"))
        data = re.sub(pattern, lambda m: m.group(1) + quoted(new).encode("utf-8"), data)
    return data


def rename_documents(layout, project, mapping, notes):
    for path in layout.settings_files(project):
        text = read(path).decode("utf-8")
        new_text = rename_settings(text, mapping, notes, os.path.basename(path))
        if new_text != text:
            tomllib.loads(new_text)
            write(path, new_text.encode("utf-8"))
    changed = []
    for path in layout.authored_files(project):
        data = read(path)
        new_data = rename_references(data, mapping)
        if new_data != data:
            write(path, new_data)
            changed.append(path)
    return changed


def in_folder(layout, project, kind):
    return json_files(os.path.join(layout.projects, kind, project))


def settle_sheets(layout, project, changed, notes):
    """One record per sheet: the one bound to a blueprint if only one is, else the last received."""
    groups = {}
    for path in in_folder(layout, project, "sheets"):
        record = read_json(path)
        groups.setdefault((record.get("revit_sheet_id"), record.get("document_title")), []).append((path, record))
    for group in groups.values():
        if len(group) < 2 or not any(p in changed for p, _ in group):
            continue
        group.sort(key=lambda g: (bool(g[1].get("blueprint")), g[1].get("received_at", "")))
        for path, record in group[:-1]:
            os.remove(path)
            notes.append("Sheet %s was stored under two names: removed the copy %s."
                         % (record.get("sheet_number"), os.path.basename(path)))


def settle_assignments(layout, project, changed, notes):
    """One assignment per room: the last saved."""
    groups = {}
    for path in in_folder(layout, project, "assignments"):
        record = read_json(path)
        room = record.get("room", {})
        groups.setdefault((room.get("model_id"), room.get("room_id")), []).append((path, record))
    for group in groups.values():
        if len(group) < 2 or not any(p in changed for p, _ in group):
            continue
        group.sort(key=lambda g: g[1].get("taken_at", ""))
        for path, record in group[:-1]:
            os.remove(path)
            notes.append("Room %s had two assignments: kept the newer, removed %s (blueprint %s)."
                         % (record.get("room_name") or record["room"]["room_id"], os.path.basename(path),
                            record.get("blueprint_id")))


def settle_tasks(layout, project, changed, notes):
    """One live task per kind and room: the older one is dismissed, never deleted."""
    groups = {}
    for path in in_folder(layout, project, "tasks"):
        record = read_json(path)
        if record.get("state") in LIVE_TASKS:
            key = (record.get("kind"), record.get("model_id"), record.get("room", {}).get("room_id"))
            groups.setdefault(key, []).append((path, record))
    for group in groups.values():
        if len(group) < 2 or not any(p in changed for p, _ in group):
            continue
        group.sort(key=lambda g: g[1].get("updated_at", ""))
        for path, record in group[:-1]:
            record["state"] = "dismissed"
            write_json(path, record)
            notes.append("Two live tasks for one room: dismissed the older (%s)." % record.get("id"))


def settle_tag_samples(layout, project, changed, notes):
    """A sample lives in one rule, once: the copy in the most recently updated rule stays."""
    rules = [(p, read_json(p)) for p in in_folder(layout, project, "tagrules")]
    rules.sort(key=lambda r: r[1].get("updated_at", ""), reverse=True)
    seen = set()
    removed = 0
    touched = []
    for path, rule in rules:
        kept = []
        for sample in reversed(rule.get("samples", [])):
            source = sample.get("source", {})
            key = (source.get("sheet", {}).get("document_title"), source.get("tag_id"), source.get("element_id"))
            if key in seen:
                continue
            seen.add(key)
            kept.append(sample)
        lost = len(rule.get("samples", [])) - len(kept)
        if lost:
            removed += lost
            touched.append((path, dict(rule, samples=list(reversed(kept)), sample_count=len(kept))))
    for path, rule in touched:
        if rule["samples"]:
            write_json(path, rule)
        else:
            os.remove(path)
    if removed:
        notes.append("Removed %d tag sample(s) held twice. A rule's position is worked out again the next "
                     "time its sheets are pushed." % removed)


def settle_connections(layout, project, changed, notes):
    path = os.path.join(layout.projects, "connections", project + ".json")
    if path not in changed:
        return
    document = read_json(path)
    removed = []

    def walk(value, key):
        if isinstance(value, dict):
            return {k: walk(v, k) for k, v in value.items()}
        if isinstance(value, list):
            items = [walk(v, None) for v in value]
            if key in ("rooms", "disconnects"):
                unique = [v for i, v in enumerate(items) if v not in items[:i]]
                removed.extend([key] * (len(items) - len(unique)))
                return unique
            return items
        return value

    document = walk(document, None)
    if removed:
        write_json(path, document)
        notes.append("Removed %d room entry(ies) listed twice in the connections." % len(removed))


# ---------------------------------------------------------------- backup

def backup(layout, projects, folder):
    items = []

    def keep(path):
        if not os.path.exists(path):
            return
        copy = os.path.join(folder, str(len(items)))
        if os.path.isdir(path):
            shutil.copytree(path, copy)
        else:
            shutil.copy2(path, copy)
        items.append({"path": path, "copy": os.path.basename(copy)})

    os.makedirs(folder)
    for project in projects:
        keep(os.path.join(layout.store, project))
        for path in layout.settings_files(project):
            keep(path)
        for kind in AUTHORED:
            keep(os.path.join(layout.projects, kind, project))
        keep(os.path.join(layout.projects, "connections", project + ".json"))
    write_json(os.path.join(folder, "restore.json"), items)


def restore(folder):
    index = os.path.join(folder, "restore.json")
    if not os.path.isfile(index):
        raise Refused("%s is not a backup made by this script." % folder)
    for item in read_json(index):
        path, copy = item["path"], os.path.join(folder, item["copy"])
        if os.path.isdir(copy):
            shutil.rmtree(path, ignore_errors=True)
            shutil.copytree(copy, path)
        else:
            os.makedirs(os.path.dirname(path), exist_ok=True)
            shutil.copy2(copy, path)


def leftovers(layout, project, mapping):
    """Files that still hold an old name as a whole value: somewhere this script does not know about."""
    found = []
    paths = layout.authored_files(project) + layout.settings_files(project) + [layout.manifest_path(project)]
    for path in paths:
        text = read(path).decode("utf-8")
        found += ["%s still names %s" % (path, old) for old in mapping if quoted(old) in text]
    return found


def apply(layout, mappings, backup_folder):
    """`mappings` is `{project: {old: new}}`. Everything is checked, then backed up, then written;
    a failure part way puts the backup back. Returns the notes of what was settled."""
    for project, mapping in mappings.items():
        check(layout, project, mapping)
    backup(layout, sorted(mappings), backup_folder)
    notes = []
    try:
        for project, mapping in sorted(mappings.items()):
            rewrite_manifest(layout, project, mapping)
            move_snapshots(layout, project, mapping, notes)
            changed = rename_documents(layout, project, mapping, notes)
            for settle in (settle_sheets, settle_assignments, settle_tasks, settle_tag_samples,
                           settle_connections):
                settle(layout, project, changed, notes)
            notes += leftovers(layout, project, mapping)
    except BaseException:
        print("\nSomething failed; putting everything back from %s" % backup_folder)
        restore(backup_folder)
        raise
    return notes


# ---------------------------------------------------------------- the command

def installed_settings():
    base = os.path.join(os.environ.get("LOCALAPPDATA", ""), "RoomMate", "settings")
    return os.path.join(base, "server.toml"), os.path.join(base, "projects")


def server_listening(port):
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=0.5):
            return True
    except OSError:
        return False


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--server-settings", help="server.toml (default: the installed copy's)")
    parser.add_argument("--project-settings", help="the project settings folder (default: the installed copy's)")
    parser.add_argument("--project", help="only this project id")
    parser.add_argument("--user", action="append", default=[], help="a Revit user name; repeatable")
    parser.add_argument("--rename", action="append", default=[], metavar="OLD=NEW", help="repeatable")
    parser.add_argument("--list", action="store_true", help="show the models and stop")
    parser.add_argument("--apply", action="store_true", help="write the changes without asking")
    parser.add_argument("--backup-dir", help="where to copy what is changed (default: beside the store)")
    parser.add_argument("--port", type=int, default=5151, help="the port the server uses")
    parser.add_argument("--server-is-stopped", action="store_true",
                        help="go on although something answers on the server's port")
    parser.add_argument("--restore", metavar="BACKUP", help="put a backup back and stop")
    args = parser.parse_args(argv)

    try:
        writing = not args.list
        if writing and not args.server_is_stopped and server_listening(args.port):
            raise Refused("Something answers on port %d. Stop the RoomMate server first (or, if that is not "
                          "this store's server, add --server-is-stopped)." % args.port)
        if args.restore:
            restore(args.restore)
            print("Restored from %s" % args.restore)
            return 0

        server_default, projects_default = installed_settings()
        layout = Layout(args.server_settings or server_default, args.project_settings or projects_default)
        projects = layout.project_ids()
        if args.project:
            if args.project not in projects:
                raise Refused("The store has no project '%s' (it has: %s)." % (args.project, ", ".join(projects)))
            projects = [args.project]
        print("Store: %s\nProject settings: %s" % (layout.store, layout.projects))

        if args.list:
            for project in projects:
                stored = set(layout.stored_models(project))
                print("\nProject '%s'" % project)
                for name in layout.all_names(project):
                    print("  %s%s" % (name, "" if name in stored else "   (only mentioned, nothing stored)"))
            return 0

        mappings = {}
        if args.rename:
            wanted = {}
            for pair in args.rename:
                old, sep, new = pair.partition("=")
                if not sep or not old or not new:
                    raise Refused("--rename wants OLD=NEW, not %r" % pair)
                wanted[old] = new
            found = set()
            for project in projects:
                names = layout.all_names(project)
                mine = {o: n for o, n in wanted.items() if o in names and o != n}
                found |= set(mine)
                if mine:
                    mappings[project] = mine
            missing = sorted(set(wanted) - found)
            if missing:
                raise Refused("No such model: %s (see --list)." % ", ".join(missing))
        for project in projects:
            if args.user:
                by_user = mapping_for_users(layout.all_names(project), args.user)
                by_user.update(mappings.get(project, {}))
                if by_user:
                    mappings[project] = by_user
            elif not args.rename:
                chosen = ask(layout, project, [])
                if chosen:
                    mappings[project] = chosen

        if not mappings:
            print("\nNothing to rename.")
            return 0
        print("\nThe plan:")
        for project, mapping in sorted(mappings.items()):
            check(layout, project, mapping)
            print("\nProject '%s'\n%s" % (project, describe(layout, project, mapping)))

        if not args.apply:
            interactive = not args.rename and not args.user
            if not interactive or input("\nType yes to make these changes: ").strip().lower() != "yes":
                print("\nNothing was changed." + ("" if interactive else " Add --apply to make these changes."))
                return 0
        folder = args.backup_dir or os.path.join(
            os.path.dirname(layout.store), "rename-backups", time.strftime("%Y%m%d-%H%M%S"))
        notes = apply(layout, mappings, os.path.abspath(folder))
        print("\nDone. The files as they were are in %s" % os.path.abspath(folder))
        for note in notes:
            print("  note: %s" % note)
        return 0
    except Refused as why:
        print("\nStopped: %s" % why, file=sys.stderr)
        return 2
    except (EOFError, KeyboardInterrupt):
        print("\nStopped.", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
