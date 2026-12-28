"""Percent-encoding for the one place a URL is built from a name. No Revit needed to import it.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. Tested on CPython
(`extractor/tests/test_quoting.py`).

**Why this is not `urllib.quote`.** A Revit Batch Processor session runs an IronPython with no standard library
beside it: `from urllib import quote` raises "No module named socket" (IronPython 2.7's `urllib` imports it), so
importing `room_m.room_mate` failed there, and with it every unattended run and the sample flow that runs the Tasks.
.NET is always present where this code runs for real, so it does the encoding; CPython (the tests) uses its own.

Every caller encodes a whole path segment (a project, model or room id), so there is no `safe` set: a `/` is encoded.
"""

try:
    from System import Uri

    def quote(text, safe=""):
        """`text` as one URL path segment, every character that is not unreserved encoded."""
        return Uri.EscapeDataString(text)

except ImportError:  # CPython: the tests
    try:
        from urllib import quote as _quote
    except ImportError:  # CPython 3
        from urllib.parse import quote as _quote

    def quote(text, safe=""):
        return _quote(text, safe=safe)
