"""Send the tags read from sheets to the server's tag rules store.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one.

`POST /projects/{id}/tagrules/observations {"type_code_parameter": "...", "observations": [...]}`:
each observation is one tag as `room_m.sheet_tags.take_tags` made it, its tagged elements carrying
the type code `attach_type_codes` read. The server keeps one rule per key (the tagged item's type
code, under the project's `tag_type_code` parameter, which is sent with them) and works out where a
tag goes relative to its element; the extractor sends what it read and decides nothing. **This is
the Sheets button's route, so its tags are generic**: a blueprint push carries its tags inside the
blueprint bundle (`room_m.post_blueprints`) and the server binds them to the blueprint when the
revision is accepted (plan decision 27). Pushing the same sheet again replaces its samples.
"""

import json

try:
    from urllib import quote
except ImportError:  # CPython 3
    from urllib.parse import quote

from room_m import task_log
from room_m.batches import batches, kilobytes
from room_m.post_common import _post_content

SERVER_URL = "/projects/{}/tagrules/observations"

# A push of observations is at most this many on the server, and the request about 1 MB (`room_m.batches`).
BATCH = 2000


def observations_url(project_id):
    return SERVER_URL.format(quote(project_id, safe=""))


def all_observations(pushed):
    """Every observation of a list of sheets read by `room_m.exporters.sheets.read_sheets`."""
    out = []
    for p in pushed:
        out.extend(p.get("tags") or [])
    return out


def post_observations(project_id, observations, type_code_parameter=None):
    """POST in batches and return `(ok, status, text, outcome)`. `outcome` adds the batches'
    answers up (`samples`, `rules_changed`, `skipped`); it stops at the first batch that fails."""
    from System.Net.Http import StringContent
    from System.Text import Encoding

    total = {"samples": 0, "rules_changed": 0, "skipped": []}
    # ensure_ascii=False, as every other push here does (IronPython 2.7 and the code page).
    texts = [json.dumps(o, ensure_ascii=False) for o in observations]
    # every batch's body begins with the same settings; its closing brace is replaced by the observations
    head = json.dumps({"type_code_parameter": type_code_parameter or ""}, ensure_ascii=False)[:-1] + ', "observations": ['
    groups = batches(texts, BATCH)
    for number, group in enumerate(groups, 1):
        body = head + ",".join(group) + "]}"
        task_log.info("tag batch {} of {}: {} observation(s), {} KB".format(number, len(groups), len(group), kilobytes(body)))
        ok, status, text = _post_content(
            observations_url(project_id), StringContent(body, Encoding.UTF8, "application/json")
        )
        if not ok:
            return False, status, text, total
        try:
            answer = json.loads(text)
        except Exception:
            answer = {}
        total["samples"] += answer.get("samples", 0)
        total["rules_changed"] += answer.get("rules_changed", 0)
        total["skipped"].extend(answer.get("skipped") or [])
    return True, None, "", total
