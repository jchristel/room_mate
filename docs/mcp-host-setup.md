# Wiring the roommate MCP server into a host

`bin/mcp/` is an [MCP](https://modelcontextprotocol.io) server over **stdio**:
the host launches it as a child process, speaks JSON-RPC on stdin/stdout, and it
exposes roommate's read side (`list_projects`, `get_rooms`, `get_validation`,
`get_hierarchy_areas`, …) as tools. See [STRATEGY-MCP.md](STRATEGY-MCP.md) for
what it is and why; this file is the concrete "how do I plug it into a client".

## 0. Build it

```sh
cd .../VS/duHastApplications/roommate
cargo build --release --bin mcp        # -> target/release/mcp.exe  (drop .exe on Linux/macOS)
```

Invocation (the host runs this for you):

```
mcp.exe --server-settings <server.toml> --project-settings <projects-dir> [--server-url http://127.0.0.1:5151]
```

- `--server-settings` / `--project-settings` — the **same** files the HTTP server
  reads, so the two front doors see identical data. Their own relative paths
  (storage root, seed) resolve against the settings file's directory, so absolute
  paths here work regardless of the host's working directory.
- `--server-url` — only used by the mutating tools (`upload_reference` and the write tools
  below), which forward to the running HTTP server (the single writer). Read tools need no
  HTTP server at all.
- `--allow-writes` — turns on the **write tools**: saved reports and filter sets (`save_report`,
  `delete_saved_report`, `save_filter_set`, `delete_saved_filter_set`); `save_connections` (zones,
  links, routes, passages, reaches); blueprint assignments (`assign_blueprint`,
  `assign_blueprint_to_rooms`, `delete_assignment`, `settle_assignment_deviation`), room tasks (`dismiss_task` only: a task is what Revit later writes into the model, so no tool creates, re-sends or changes one) and blueprints
  (`update_blueprint`, `add_blueprint_revision`, `accept_pending_revision`,
  `reject_pending_revision`); tag rules (`import_tag_rules`, `delete_tag_rule`); the sheet library
  (`delete_sheet`, `accept_sheet_push`, `reject_sheet_push`); and project policy
  (`update_project_settings`, `create_project`, `activate_pending_snapshot`). **Off by default, over stdio as well**: a model changing a
  project is your decision, not something spawning the process implies. Each write is forwarded to
  the HTTP server, which validates and stores it, and every attempt (allowed or refused) is a line
  in `<project settings>/audit/mcp-writes.jsonl`. What Revit pushes (rooms, doors, windows, FF&E,
  spaces, ceilings, floors, walls, and the blueprints and sheets Revit sends) has no write tool; the
  tools that decide on a pending Revit push (accept, reject, activate) say in their description that
  the user must have asked. A blueprint cannot be made or deleted from here, and room tasks (which
  make a Revit session change a model) are not offered yet.
  A settings change keeps a backup of the file it replaces; the MCP process reads settings once at
  start, so restart it to see them.
- **stdout is the JSON-RPC transport; logs go to stderr.** Don't wrap the command
  in anything that prints to stdout.

## 1. Claude Desktop

Edit `claude_desktop_config.json` (Windows: `%APPDATA%\Claude\`, macOS:
`~/Library/Application Support/Claude/`) and add an `mcpServers` entry with
**absolute** paths (Desktop launches it with an arbitrary working directory):

```json
{
  "mcpServers": {
    "roommate": {
      "command": "C:\\Users\\janchristel\\Documents\\GitHub\\SampleCodeRevitBatchProcessor-NET8\\VS\\duHastApplications\\roommate\\target\\release\\mcp.exe",
      "args": [
        "--server-settings", "C:\\Users\\janchristel\\Documents\\GitHub\\SampleCodeRevitBatchProcessor-NET8\\VS\\duHastApplications\\roommate\\settings\\server.toml",
        "--project-settings", "C:\\Users\\janchristel\\Documents\\GitHub\\SampleCodeRevitBatchProcessor-NET8\\VS\\duHastApplications\\roommate\\settings\\projects"
      ]
    }
  }
}
```

Restart Claude Desktop; "roommate" appears in the tools list. (For `upload_drofus`
to work, also start the HTTP server and add `"--server-url", "http://127.0.0.1:5151"`.)

## 2. Claude Code

A project-scoped [`.mcp.json`](../.mcp.json) is committed at the roommate crate
root, so opening Claude Code **in the roommate directory** picks it up
automatically. It uses `cargo run` so there's nothing to pre-build and no
machine-specific path — at the cost of a one-time compile on first launch:

```json
{ "mcpServers": { "roommate": { "command": "cargo",
  "args": ["run", "-q", "--bin", "mcp", "--",
           "--server-settings", "settings/server.toml",
           "--project-settings", "settings/projects"] } } }
```

`-q` keeps cargo's status lines off stdout so they can't corrupt the JSON-RPC
stream. Relative settings paths resolve against the working directory, so launch
Claude Code from `.../roommate` (or replace them with absolute paths to launch
from anywhere). Equivalent one-liner without editing a file:

```sh
claude mcp add roommate -- cargo run -q --bin mcp -- \
  --server-settings settings/server.toml --project-settings settings/projects
```

## 2b. One shared server for a closed network

Instead of every person launching their own `mcp.exe`, run one on the machine that holds the
store and give people a URL:

```sh
ROOMMATE_MCP_TOKEN=<a shared secret> mcp.exe --server-settings <server.toml> \
  --project-settings <projects-dir> --http 5152 --bind 0.0.0.0
```

It prints the address to give out (`http://<ip>:5152/mcp`). Each person adds it to their client:

```sh
claude mcp add --transport http roommate http://<ip>:5152/mcp \
  --header "Authorization: Bearer <the shared secret>"
```

- **Loopback unless `--bind` says otherwise**, and the `Host` check is the HTTP server's: an IP
  address and this machine's own name are answered, other names need `--allow-host`.
- **The token is a shared secret, not an account.** It keeps a stray page or script out; it does
  not tell colleagues apart. With no token a network bind warns that anyone who can reach the port
  can read every project. Set it through the environment, not `--token`.
- **It is one long-lived process**: settings are read once at start, so restart it after saving
  settings in the UI. Snapshots are read from disk per call and need no restart.
- **`upload_reference` is off** over HTTP unless `--allow-upload`, since any caller could use it to
  replace reference data. Over stdio it stays on.
- It needs the same store the HTTP server uses, so run it on that machine.

## 3. Verify

Any host: after wiring, the tool list should show `get_rooms`,
`get_hierarchy_areas`, etc. A transport-level smoke test without a host:

```sh
printf '%s\n' \
 '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}' \
 '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
 '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_hierarchy_areas","arguments":{"project_id":"sample-project"}}}' \
 | target/release/mcp.exe --server-settings settings/server.toml --project-settings settings/projects
```

The `id:2` response carries the areas JSON — the same shape `GET /projects/{id}/areas` returns.
