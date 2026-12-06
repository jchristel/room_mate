"""What to say about items that are not in their room after a task wrote them.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. Imports nothing from Revit.

An item can be at exactly the point and facing it was asked for and still belong to another room, or to none: Revit
decides the room from the family's calculation point, which moves with a mirrored or resized instance. Measured on
House A (2026-12-06): 13 of 15 items placed in WC 01.11, 7 of them read by the next push as in the hall, the pantry
or no room, and the task said nothing. An audit then calls them missing, and the next update would add them again.

`room_m.apply_write` asks Revit which room each one is in; the words are here.
"""

# What a room lookup answered when it could not be made at all, as opposed to "in no room" (None).
UNREAD = "unread"

# Select By ID takes the list as it is written; past this many the log has the rest.
MAX_IDS = 40


def where(found):
    """`found` is the other room's number, None for no room, or `UNREAD`."""
    if found is None:
        return "in no room"
    if found == UNREAD:
        return "in a room that could not be read"
    return "in room {}".format(found)


def describe(stray):
    """`stray` is `{"family", "element_id", "found"}`."""
    return "'{}' (element {}) is {}".format(stray.get("family") or "?", stray["element_id"], where(stray.get("found")))


def summary(strays, checked, room_number):
    """The one line that counts them and lists their ids."""
    ids = [str(s["element_id"]) for s in strays]
    listed = ", ".join(ids[:MAX_IDS])
    if len(ids) > MAX_IDS:
        listed = "{} and {} more in the log".format(listed, len(ids) - MAX_IDS)
    return (
        "{} of {} item(s) written are not in room {} according to Revit, so a push will not count them there and an "
        "update would add them again; element ids: {}".format(len(strays), checked, room_number, listed)
    )
