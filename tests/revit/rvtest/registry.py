"""The steps a feature file may use: a pattern for each, matched against the whole step."""

import re

STEPS = []


def step(pattern):
    def register(function):
        STEPS.append((re.compile(pattern), function))
        return function

    return register


def find(text):
    """`(function, arguments)` for the one pattern matching `text`, or a ValueError."""
    found = []
    for pattern, function in STEPS:
        match = pattern.fullmatch(text)
        if match:
            found.append((function, match.groups()))
    if len(found) != 1:
        raise ValueError("{} step definitions match: {}".format(len(found), text))
    return found[0]
