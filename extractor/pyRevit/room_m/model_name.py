"""The name a Revit document is known by on the server: its model id.

`Document.Title` of a workshared LOCAL file is its file name, and Revit names that file
`<central name>_<user name>`, so every person pushing one model made a model of their own.
The id is the CENTRAL model's file name instead, which is the same for everyone:

- **Not workshared**: the title, as it always was.
- **Detached**: the title, as it is. A detached copy is a different file, and giving it the
  central model's name would let it replace that model's data.
- **Cloud model**: the title, as it is: it carries no user name (checked in Revit).
- **Workshared**: the file name of `GetWorksharingCentralModelPath`, without `.rvt`. If Revit
  cannot say, the title with `_<Application.Username>` taken off its end. That only works for the
  person whose local file it is, which is why it is second.

Nothing here imports Revit at module level, so the rules are tested on CPython.
"""

EXTENSION = ".rvt"
SEPARATOR = "_"


def without_extension(name):
    """`name` without a trailing `.rvt`: whether a title carries it depends on the machine."""
    if name.lower().endswith(EXTENSION):
        return name[:-len(EXTENSION)]
    return name


def file_stem(path):
    """The file name of a path or a server path (`\\` or `/`), without `.rvt`; empty for none."""
    if not path:
        return ""
    return without_extension(path.replace("\\", "/").split("/")[-1])


def without_user(title, username):
    """`title` with `_<username>` taken off its end, ignoring case and any `.rvt`. A title that does
    not end so is returned without its extension, and a title is never emptied."""
    stem = without_extension(title)
    if username:
        suffix = SEPARATOR + username
        if len(stem) > len(suffix) and stem.lower().endswith(suffix.lower()):
            return stem[:-len(suffix)]
    return stem


def resolve(title, workshared, detached, cloud, central_path, username):
    """The model id from a document's facts (see the module header)."""
    if not workshared or detached or cloud:
        return title
    return file_stem(central_path) or without_user(title, username)


def _read(getter, default):
    """A document fact, or `default` where this Revit or this document cannot say."""
    try:
        return getter()
    except Exception:
        return default


def _central_path(doc):
    from Autodesk.Revit.DB import ModelPathUtils

    return ModelPathUtils.ConvertModelPathToUserVisiblePath(doc.GetWorksharingCentralModelPath())


def model_id(doc):
    """The id `doc` is pushed under, and asks for its tasks by."""
    return resolve(
        doc.Title,
        _read(lambda: doc.IsWorkshared, False),
        _read(lambda: doc.IsDetached, False),
        _read(lambda: doc.IsModelInCloud, False),
        _read(lambda: _central_path(doc), ""),
        _read(lambda: doc.Application.Username, ""),
    )
