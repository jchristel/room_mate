"""The live Revit session, through RevitBatchProcessor's task server (`server/remote/vm.py`, its tunnel already up).

Each call is one script: the head, the Revit side library, and one function call whose answer is printed on a line
of its own. The session's changes are kept; the model is never saved."""

import json
import subprocess
import sys
import time
import uuid
from pathlib import Path

MARK = "@@RESULT "
REMOTE_LIB = "Documents/temp/rmtest-suite"

HEAD = '''import os, sys, json, traceback
LIB = os.path.join(os.environ["APPDATA"], "pyRevit", "Extensions", "RoomMate.extension", "lib")
for _m in [m for m in sys.modules if m.split(".")[0] in ("room_m", "duHast")]:
    del sys.modules[_m]
sys.path.insert(0, LIB)
sys.path.insert(0, os.path.join(os.environ["USERPROFILE"], "Documents", "temp", "rmtest-suite"))
os.environ["ROOMMATE_SERVER"] = {server!r}
PROJECT = {project!r}
'''


class Session:
    def __init__(self, config, repo):
        sys.path.insert(0, str(Path(config["rbp_repo"]).expanduser() / "server" / "remote"))
        import vm

        self.vm, self.host, self.repo = vm, config["vm"], Path(repo)
        self.library = (self.repo / "tests" / "revit" / "revit_side" / "lib.py").read_text(encoding="utf-8")
        self.head = None
        self.versions = {}

    def copy_add_in(self, duhast=None):
        """The branch's add-in library, to a folder of the suite's own; duHast stays the installed one."""
        self._ssh('powershell -NoProfile -Command "Remove-Item -Recurse -Force -ErrorAction SilentlyContinue '
                  '$env:USERPROFILE\\\\{0}; New-Item -ItemType Directory $env:USERPROFILE\\\\{0} | Out-Null"'.format(
                      REMOTE_LIB.replace("/", "\\\\")))
        subprocess.run(["scp", "-q", "-r", str(self.repo / "extractor" / "pyRevit" / "room_m"),
                        "{}:{}/".format(self.host, REMOTE_LIB)], check=True)
        if duhast:
            subprocess.run(["scp", "-q", "-r", str(Path(duhast).expanduser()),
                            "{}:{}/".format(self.host, REMOTE_LIB)], check=True)

    def _ssh(self, command):
        return subprocess.run(["ssh", "-o", "BatchMode=yes", self.host, command], check=True,
                              capture_output=True, text=True).stdout

    def current(self):
        return self.vm.api("session")

    def start(self, model, server_url):
        if self.current():
            raise RuntimeError("the task server already has a session: not ended, as it may be someone's")
        self.rbp_project = model["rbp_project"]
        self.head = HEAD.format(server=server_url, project=model["server_project"])
        self.vm.checked("projects/%s/session" % self.vm.quoted(self.rbp_project), body={"file": model["file"]})
        self.versions = self.call("versions", timeout=900)

    def end(self):
        if not self.current():
            return
        self.vm.checked("session/end", post=True)
        for _ in range(120):
            if not self.current():
                break
            time.sleep(2)
        time.sleep(15)  # Revit is still closing when the server forgets the session

    def call(self, function, timeout=1300, **arguments):
        # the answer is found by this call's own token: the console can still carry an earlier step's output
        mark = "{}{} ".format(MARK, uuid.uuid4().hex)
        script = "{}\n{}\n_run({!r}, {!r}, {!r})\n".format(
            self.head, self.library, function, json.dumps(arguments), mark)
        local = Path(self.work) / "step.py"
        local.write_text(script, encoding="utf-8")
        name = self.vm.send(self.rbp_project, str(local), "rmtest_step.py")
        end = time.time() + timeout
        while True:
            try:
                asked = self.vm.checked("session/run", body={"script": name, "keep_changes": True})
                break
            except (OSError, SystemExit):  # Revit is still opening the model, or busy
                if time.time() > end:
                    raise RuntimeError("the session did not take the step")
                time.sleep(5)
        run, number = asked["id"], asked["number"]
        position, console, closing = None, "", None
        while True:
            try:
                request = self.vm.api("runs/" + run)["session"]["requests"][number - 1]
                position = request["console_from"] if position is None else position
                chunk = self.vm.api("runs/%s/files/0/console?from=%d" % (run, position))
            except (OSError, KeyError, IndexError):
                if time.time() > end:
                    raise RuntimeError("no answer from the session")
                time.sleep(3)
                continue
            console += chunk["text"]
            position = chunk["next"]
            if request["state"] not in ("waiting", "running"):
                # the console can arrive after the request is reported as done
                closing = closing or time.time() + 40
                if not chunk["text"] and (mark in console or time.time() > closing):
                    break
            elif time.time() > end:
                raise RuntimeError("the step ran past {} s".format(timeout))
            time.sleep(2)
        self.console.write("\n== {} {}\n{}".format(function, json.dumps(arguments), console))
        for line in console.splitlines():
            if mark in line:
                answer = json.loads(line.split(mark, 1)[1])
                if "error" in answer:
                    raise RuntimeError("Revit: " + answer["error"])
                return answer["value"]
        raise RuntimeError("the step gave no result (request {}); see the console log".format(request["state"]))
