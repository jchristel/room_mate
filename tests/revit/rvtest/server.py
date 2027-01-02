"""A RoomMate server of the run's own: empty storage, the fixture project settings, thrown away afterwards."""

import json
import shutil
import socket
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path


class Reply:
    def __init__(self, status, body):
        self.status, self.body = status, body

    @property
    def ok(self):
        return self.status < 300


class Server:
    def __init__(self, repo, work, fixtures, project, port, host):
        self.repo, self.work, self.project, self.port = Path(repo), Path(work), project, port
        self.url = "http://{}:{}".format(host, port)
        shutil.copytree(fixtures, self.work / "projects")
        (self.work / "data").mkdir()
        (self.work / "server.toml").write_text('[storage]\nroot = "{}"\n'.format(self.work / "data"), encoding="utf-8")
        with socket.socket() as probe:
            if probe.connect_ex(("127.0.0.1", port)) == 0:
                raise RuntimeError("something already listens on port {}: not started over it".format(port))
        self.log = open(self.work / "server.log", "w", encoding="utf-8")
        self.process = subprocess.Popen(
            [str(self.repo / "target" / "debug" / "roommate"), "--server-settings", str(self.work / "server.toml"),
             "--project-settings", str(self.work / "projects"), "--bind", "0.0.0.0", "--port", str(port)],
            cwd=str(self.repo), stdout=self.log, stderr=subprocess.STDOUT)
        for _ in range(100):
            try:
                self.call("/tasks")
                return
            except OSError:
                time.sleep(0.2)
        self.stop()
        raise RuntimeError("the server did not start, see {}".format(self.work / "server.log"))

    def call(self, path, body=None, method=None, root=False):
        base = "http://127.0.0.1:{}".format(self.port)
        if not root:
            base += "/projects/" + urllib.parse.quote(self.project)
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(base + path, data=data, method=method,
                                         headers={"Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(request, timeout=900) as response:
                text = response.read()
                return Reply(response.status, json.loads(text) if text else None)
        except urllib.error.HTTPError as error:
            return Reply(error.code, error.read().decode(errors="replace"))

    def get(self, path, **kwargs):
        reply = self.call(path, **kwargs)
        if not reply.ok:
            raise RuntimeError("GET {}: {} {}".format(path, reply.status, reply.body))
        return reply.body

    def post(self, path, body):
        reply = self.call(path, body)
        if not reply.ok:
            raise RuntimeError("POST {}: {} {}".format(path, reply.status, reply.body))
        return reply.body

    def stop(self):
        self.process.terminate()
        try:
            self.process.wait(20)
        finally:
            self.log.close()
