"""Generators for lifetime_donor_ranking (tests/module_diff.py). The flow graph and the evidence dict are stand-ins that
write themselves as the wire encoding (see later_local_phases.py); evidence is a tagged value tree, [tag, payload]."""
import hashlib
from types import SimpleNamespace
from .later_local_phases import Flow, Wire

NAMES = ["a", "b", "c", "d"]


def tree(v):
    if v is None:
        return ["n"]
    if isinstance(v, bool):
        return ["b", int(v)]
    if isinstance(v, int):
        return ["i", v]
    if isinstance(v, str):
        return ["s", v]
    if isinstance(v, list):
        return ["l", [tree(x) for x in v]]
    return ["d", [[k, tree(x)] for k, x in v.items()]]


class Evidence(Wire, dict):
    """A real dict for the Python that the diff encoder writes as `[tree]`."""
    def __init__(self, data):
        dict.__init__(self, data)
        Wire.__init__(self, [tree(data)])

    @property
    def __class__(self):
        return list

    def __iter__(self):
        return iter(self._wire)


def sha(text):
    return hashlib.sha256(text.encode()).hexdigest()


def rank(rng):
    good = rng.random() < .6  # most gates open, so the ranking itself is exercised
    n = rng.randint(3, 7) if good else rng.randint(1, 7)
    lines, nodes, pos = [], [], 0
    for k in range(n):
        name = rng.choice(NAMES)
        text = rng.choice([f"{name} = foo(1);", f"{name} = 2;", f"bar({name});", f"baz();", "x(y);"]) + "\n"
        lines.append(text)
        defines = {name} if text.startswith(name + " =") and rng.random() < .9 else set()
        if rng.random() < .05:
            defines.add(rng.choice(NAMES))
        nodes.append(SimpleNamespace(start=pos, end=pos + len(text), successors=[], defines=defines, live=set()))
        pos += len(text)
    source = "".join(lines)
    if not good and rng.random() < .06:
        source = "#line 5\n" + source if rng.random() < .5 else source + "# 12 \"x.c\"\n"
    clean = source if rng.random() < .9 else source.replace(";", " ")
    phase = [0] if good else rng.sample(range(n), rng.randint(1, min(n, 3))) if rng.random() < .97 else rng.choice([[], [n + 2]])
    donors = rng.sample(NAMES, rng.randint(0, 4))
    header = rng.choice(["", "int x;\n", "typedef int T;"])
    values = []
    for line in range(1, n + 2):
        if rng.random() < (.9 if good else .7):
            v = {"source_lines": [line] + ([line + 1] if rng.random() < .1 else []),
                 "calls_crossed": rng.choice([0, 1, 2, 3, -1, True, None, "1"]) if rng.random() < (.1 if good else .9) else rng.choice([0, 1, 2]),
                 "allocation_rank": rng.choice([0, 1, 5, -2, None, False, 2, 3])}
            if rng.random() < .1:
                v["source_lines"] = [line]
            values.append(v)
            if rng.random() < (.03 if good else .1):
                values.append(dict(v))  # an ambiguous line
    if not good and rng.random() < .05:
        values.append(5)
    trace = {"source_sha256": sha(source) if good or rng.random() < .93 else "0" * 64,
             "header_sha256": sha(header) if good or rng.random() < .96 else "ab",
             "values": values}
    allocation = {}
    if rng.random() < .5:
        allocation = {"values": values if rng.random() < .8 else [], "truncated": not good and rng.random() < .05}
        trace["values"] = [] if rng.random() < .5 else trace["values"]
    if not good and rng.random() < .05:
        trace["truncated"] = True
    evidence = {"value_trace": trace, "allocation": allocation}
    if not good and rng.random() < .03:
        trace["values"] = rng.choice([None, 5])
    if not good and rng.random() < .03:
        evidence = rng.choice([{}, {"value_trace": None}, {"allocation": {}}])
    ev = Evidence(evidence) if good or rng.random() > .02 else None
    return [Flow(clean, nodes), phase, donors, ev, source, header]


FUNCTIONS = {"lifetime_donor_ranking.rank": rank}
