"""Generators for later_local_phases (tests/module_diff.py).

The flow graph and the dominator map are objects in the Python; here they are small stand-ins whose iteration yields the
wire encoding the Rust side reads (`__class__` says list, so the diff encoder walks them)."""
from types import SimpleNamespace


class Wire:
    """A stand-in that the diff encoder writes as the list `wire` while behaving as `real` for the Python."""
    def __init__(self, wire):
        self._wire = wire

    @property
    def __class__(self):
        return list

    def __iter__(self):
        return iter(self._wire)


class Flow(Wire):
    def __init__(self, clean, nodes):
        super().__init__([clean, [[n.start, n.end, n.successors, sorted(n.defines), sorted(n.live)] for n in nodes]])
        self.nodes = nodes
        self.part = SimpleNamespace(clean=clean)


class Dom(Wire, dict):
    def __init__(self, table):
        dict.__init__(self, table)
        Wire.__init__(self, [[k, sorted(v)] for k, v in table.items()])

    @property
    def __class__(self):
        return list

    def __iter__(self):
        return iter(self._wire)


VARS = ["x", "i", "t", "v"]
STATEMENTS = ["foo({v});", "y = {v} * 2;", "bar({v}, 1);", "{w} = {v};", "{v} = 1;", "{v} += 2;", "{v}++;", "--{v};", "foo({v});", "y = {v} * 2;", "{w} = 3;", "if ({v}) {{", "{v}  -= 1;", "{v} == 2;",
              "{v}[0] = 1;", "++ {v};", "{v}<<= 1;", "{v} |= 4;", "return;", "{v} = {w};", "{v}\t%= 3;"]


def region(rng):
    n = rng.randint(66, 80) if rng.random() < .03 else rng.randint(1, 6)  # the large ones reach LIMIT
    v = rng.choice(VARS)
    pieces, nodes, pos = [], [], 0
    for k in range(n):
        s = rng.choice(STATEMENTS).format(v=v if rng.random() < .97 else "z", w=rng.choice(VARS)) + rng.choice(["\n", " ", ""])
        pieces.append(s)
        start = pos
        pos += len(s)
        if rng.random() < .1 and k:
            start = max(0, start - rng.randint(0, 3))  # ties and overlaps between node spans
        if rng.random() < .03:
            succ = [rng.randint(n, n + 1)]
        elif n > 60 and k + 1 < n:
            succ = [k + 1]
        elif rng.random() < .8:
            succ = [x for x in range(k + 1, n) if rng.random() < .7][:2]  # forward edges: acyclic
        else:
            succ = rng.sample(range(n), min(n, rng.randint(0, 2)))  # may close a loop
        defs = {v} if rng.random() < .1 else set()
        if rng.random() < .1:
            defs.add(rng.choice(VARS))
        live = {v} if rng.random() < .95 else set()
        nodes.append(SimpleNamespace(start=start, end=pos, successors=succ, defines=defs, live=live))
    clean = "".join(pieces)
    index = (0 if rng.random() < .7 else rng.randrange(n)) if rng.random() < .98 else n + 1
    doms = {}
    for c in range(n):
        if rng.random() < .985:
            doms[c] = {index} | {x for x in range(n) if rng.random() < .6}
            if rng.random() < .015:
                doms[c].discard(index)
    variable = v if rng.random() < .95 else rng.choice(["", "a.b", "z"])
    return [Flow(clean, nodes), index, variable, Dom(doms)]


FUNCTIONS = {"later_local_phases.region": region}
