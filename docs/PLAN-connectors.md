# Plan: connectors (read-only dRofus first)

**Nothing here is built.** Reviewed and planned 2026-12-03. As parts ship, delete their description
here (see [Coding Conventions](CODING-CONVENTIONS.md), "Code documents what is built").

## Goal

A read-only connection to dRofus for rooms and for the FF&E in rooms, refreshed by hand, never
polled. Built as a connector type, so another product can be added the same way.

## Decisions

| Decision | Detail |
|---|---|
| The server fetches | The browser never calls dRofus |
| Manual refresh only | No polling, no schedule, no contact with dRofus at startup |
| The saved key is used when there is one | The key the dRofus MCP setup saved, read by the server under its own account. RoomMate only reads it |
| Otherwise the key is pasted | Used for that fetch and never written to a file, store, log or snapshot |
| Refresh only from the server computer | Accepted from loopback only (an SSH tunnel counts), with the saved key or a pasted one. No option to refresh over a network |
| Shared machines can switch the saved key off | A server setting, on by default |
| Connection settings hold no secret | Name, connector type, host, database, project; edited from the server computer only |
| Read only | No write to dRofus |

OAuth is a possible later login method and is not part of this plan. It needs dRofus to register
RoomMate as a client; see `crates/drofus-mcp/AUTH.md`.

## Assumed unless changed

1. FF&E in rooms is compared as **counts per room and item**, never instance by instance.
2. The dRofus items that count are those marked **to be modelled**.
3. Several dRofus projects are supported as **named connections**.

## What exists to build on

- **Reference sources** (`reference`, `ReferenceSourceConfig`): entity-scoped tables joined to
  elements by a key property, stored as dated snapshots, read by filters, colour plans, validation
  and milestone pins. A connector refresh produces the same table and goes through the same
  validate, store and reload path as an upload (`settings_api::upload_reference`).
- **`ReferenceOrigin`** already anticipates an API origin beside `Upload`.
- **`crates/drofus-mcp`** has the endpoint inventory (`ENDPOINTS.md`), address parsing
  (`config`), the `Authorization: Reference {key}` sign-in (`auth`) and the HTTP rules (https off
  loopback, no redirects, the key never in an error). RoomMate would depend on it as a library; the
  crate still depends on nothing here. Its tool call path is capped for a model's context, so a bulk
  paged "list all" is needed. RoomMate's own `reqwest` is built without TLS.

## Keys, measured on a large real project's latest snapshots

| | Revit property | Filled |
|---|---|---|
| Rooms | `drofus_room_id` | all rooms but one |
| FF&E, type | `drofus_item_id` | 97% |
| FF&E, instance | `drofus_occurrence_id` | 3% |

The rest of `drofus_occurrence_id` holds the **text `None`**, which must be read as blank. Occurrence
ids come in two formats and one can be shared by many elements. Several thousand combinations of room
and item have more than one element. So rooms join one to one, FF&E item data joins many to one, and
room contents is a count comparison.

## Design

### Connector

A small object-safe trait, in its own module with no `axum`: its kind, the connection fields the page
asks for, test a connection, list the available fields, fetch a dataset as a table. Datasets: rooms,
item catalogue, room contents. Neutral names: record id, room key, item key, quantity. Keep it to
what dRofus needs until a second product shows what really differs.

### Settings: a dRofus attribute configuration drives the rooms source

Connections are server level. A project's reference source names one and a **room attribute
configuration** chosen from the ones dRofus holds. The configuration defines which room properties
are loaded and, by its key element, how a dRofus room is connected to a room in the model.

| Element of the configuration | Used as |
|---|---|
| `direction = "Key"` | The join: `drofus_attribute_id` is the dRofus side, `external_attribute_id` / `external_attribute_label` identify the Revit parameter holding the key |
| `direction = "ToExternalApplication"` | A loaded column, appended to the matched room: labelled `drofus_attribute_label`, reconciled against the Revit parameter the element names |
| `direction = "ToDrofus"` | Ignored: it carries Revit values into dRofus, which RoomMate does not do |

The result behaves exactly like a CSV import: rooms are matched on the key and the dRofus values
appended to them. That is the existing two-header reference table (label row, Revit parameter row, key first), so
validation and everything downstream applies unchanged.

```toml
[sources.reference.drofus]
type = "connector"
entity = "rooms"
connection = "main"
attribute_configuration = 12
```

- The configuration is read again at every refresh, so a change made in dRofus follows. The snapshot
  records what it was built from.
- Exactly one key element is required; none or several is refused with the reason.
- The page shows the chosen configuration's elements and the Revit parameter each resolves to,
  checked against the stored property dictionary. Where the dRofus side does not name a parameter
  RoomMate knows, the user picks one, and that override is stored with the source.
- Only values read from dRofus are of interest. Nothing is ever written.

Taken from the duHast PushIt client (`duHastRevitApplications/PushIt`, `DrofusDataSource`):

- `GET /attributeconfigurations?$filter=config_type eq 'room'`. Its code notes that `$skip=0` causes
  a 500 on some project instances, so the first page is asked for without it.
- `OPTIONS /rooms` gives every property's id, name, data type and unit.
- `GET /rooms?$select=<the key and loaded attribute ids>`, paged by 500.
- `applicable_to` is empty in live answers and cannot be used to filter.
- PushIt uses a configuration only to narrow which dRofus values are offered for mapping, and
  ignores `external_attribute_*`. RoomMate takes the mapping itself from the configuration, so what
  those fields hold for a room configuration must be confirmed (step 0). Its source says they
  reference Revit built-in parameters, so either may be an internal identifier rather than the name
  RoomMate stores. **Do not assume the label is the parameter name**: take a value only when it is a
  property in the stored dictionary, translate known built-in identifiers, and otherwise leave the
  element unresolved for the user to choose.

### Refresh

Fetch, build the table, validate, store a snapshot, reload. A failed or partial fetch stores nothing;
no rows is refused; a large drop in rows is warned. It runs in the background with progress, one at a
time per source, holding a key in memory only until it ends. The page shows when it last ran.

### Key handling

- The saved key is read from the OS credential store (`drofus_mcp` `keystore`; Windows, macOS) or the
  key file the setup writes. It is found only if the server runs under the account that saved it.
  Reading across the two programs is untested, and macOS may prompt.
- **Loopback does not prove who is asking.** Anyone else signed in to the same computer can refresh
  with the server account's saved key. They never see it, but the data is fetched with its owner's
  dRofus rights. That is what the server setting is for.
- The page learns only whether a saved key exists. A pasted key takes priority.
- The Windows setup script stops before saving a key when Claude Code is not installed; such a user
  pastes.
- A pasted key is sent in a header or body, never in a URL; held as the crate's `Secret`.
- The page shows the host beside the key field, and the server refuses a request whose host is no
  longer the connection's.
- Only `*.drofus.com` unless the server's own configuration adds a host.
- A reverse proxy on the server computer makes every request look local. It must not be used to
  forward key requests from elsewhere.
- Refreshed data is visible to everyone who can reach the server, whatever their dRofus rights.

### Room contents

dRofus occurrences summed by room and item, against Revit elements grouped by the room's dRofus key
and the element's item key, across all models. Reported per row: matched, short, over, not modelled,
not in dRofus, element without a key, room not linked, element in no room. Follows the project's
nested-components policy. It is its own dataset read by its own service, not the element join, with an
HTTP read, an MCP tool, a room panel, colouring and a CSV report.

## Phases, one pull request each

| Step | Delivers |
|---|---|
| 0. Check against real data | No new code, see below |
| 1. Connections | Connection settings, saved key or key field, test, choose a room attribute configuration and see what it resolves to |
| 2. Rooms | Connector trait, refresh of the configuration's room properties |
| 3. FF&E item data (deferred until rooms are done) | An `ffe` source from the item catalogue, keyed on `drofus_item_id` |
| 4. Room contents (deferred) | The count comparison and its views |
| Later | A second connector; OAuth |

## Step 0: what the endpoint list cannot answer

The crate and the API definition say which endpoints and fields exist. They do not say what a real
project holds. Run these with the existing dRofus MCP server and the user's own key:

1. What do `external_attribute_id` and `external_attribute_label` hold in a room attribute
   configuration, and which element carries `Key`? Step 1 depends on this.
2. Which properties may this user select on rooms, occurrences and items (`OPTIONS`)?
3. Can a room request return its room function levels (building, department, functional group), or
   does that take further requests?
4. Is `drofus_item_id` in Revit the same number as `Occurrence.article_id` and `Item.id`, and
   `drofus_room_id` the same as `Room.id`?
5. What do `quantity`, `net_quantity` and `existing_quantity` hold, and which is the planned count?
6. Is `to_be_drawn` filled well enough to choose the items?
7. How many rows, and how long does a full fetch take? (Paging at volume may only show in step 1.)

Answers to 4 to 6 can change steps 2 to 4. Note that data read through the MCP server enters the
assistant's conversation.
