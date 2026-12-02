"""Cut a push of many authored things (sheets, tag observations) into requests of a bounded size. No Revit in it.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. Tested on CPython
(`extractor/tests/test_batches.py`).

Model snapshots are streamed (`post_common.gzip_ndjson_body`) because a snapshot replaces a model's state whole. A
sheet or a tag observation is kept on its own by the server, so a push of them may be as many requests as it likes,
and then does not grow with what a person ticked.
"""

# the characters one request aims to stay under: about 1 MB, as the library page's own import does
BATCH_CHARS = 1000000


def batches(texts, max_count, max_chars=BATCH_CHARS):
    """`texts` (each item already as JSON) in order, in lists of at most `max_count` items and about `max_chars`
    characters. An item larger than that goes alone: it cannot be cut."""
    out, current, size = [], [], 0
    for text in texts:
        if current and (len(current) >= max_count or size + len(text) > max_chars):
            out.append(current)
            current, size = [], 0
        current.append(text)
        size += len(text)
    if current:
        out.append(current)
    return out


def kilobytes(text):
    """A request body's size for the log, in (thousands of) characters."""
    return (len(text) + 500) // 1000
