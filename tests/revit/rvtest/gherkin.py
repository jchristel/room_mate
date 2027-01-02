"""A reader for the part of Gherkin these tests use: Feature, Background, Scenario, Given/When/Then/And/But, tags,
comments. Anything else (outlines, tables, doc strings) is an error, so a file cannot be half understood."""

from dataclasses import dataclass, field

KEYWORDS = ("Given", "When", "Then", "And", "But")


@dataclass
class Step:
    keyword: str  # Given, When or Then: And and But take the one before
    text: str
    line: int


@dataclass
class Scenario:
    name: str
    tags: tuple
    steps: list = field(default_factory=list)


@dataclass
class Feature:
    name: str
    path: str
    tags: tuple
    background: list = field(default_factory=list)
    scenarios: list = field(default_factory=list)


def parse(text, path="<text>"):
    feature, steps, tags, previous = None, None, [], None

    def wrong(number, why):
        raise ValueError("{}:{}: {}".format(path, number, why))

    for number, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("@"):
            tags += [t[1:] for t in line.split() if t.startswith("@")]
        elif line.startswith("Feature:"):
            if feature:
                wrong(number, "one Feature to a file")
            feature = Feature(line[len("Feature:"):].strip(), path, tuple(tags))
            tags = []
        elif feature is None:
            wrong(number, "the file must start with Feature:")
        elif line.startswith("Background:"):
            if feature.scenarios:
                wrong(number, "Background comes before the scenarios")
            steps, previous = feature.background, None
        elif line.startswith("Scenario:"):
            scenario = Scenario(line[len("Scenario:"):].strip(), tuple(feature.tags) + tuple(tags))
            feature.scenarios.append(scenario)
            steps, previous, tags = scenario.steps, None, []
        elif line.split(" ", 1)[0] in KEYWORDS:
            if steps is None:
                wrong(number, "a step outside a Background or Scenario")
            keyword, _, rest = line.partition(" ")
            if keyword in ("And", "But"):
                if previous is None:
                    wrong(number, "{} with nothing before it".format(keyword))
                keyword = previous
            previous = keyword
            steps.append(Step(keyword, rest.strip(), number))
        elif steps is None or steps:
            wrong(number, "not understood: {}".format(line))
        # else: free text describing the scenario, before its first step
    if feature is None:
        wrong(1, "no Feature:")
    return feature
