"""Generators for arm_constant_pair (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "draw", "f"]
NUMS = ["0x200", "0x400", "1", "0x10u", "512L"]


def pick(rng):
    c = rng.choice(["hires", "hires != 0", "a <= b", "x == 1", "f(x)", "q->z", "a ? b"])
    return f"dtdy = {c} ? {rng.choice(NUMS)} : {rng.choice(NUMS)};"


def scale(rng):
    w = rng.choice(["dsdx", "u", "dtdy", "dsdx"])
    return f"{w} = ({rng.choice(NUMS)} * {rng.choice(['w', 'r->w', '(a + b)'])}) / {rng.choice(['cw', '2', 'ch'])};"


def stmt_if(rng):
    w = rng.choice(["dsdx", "u"])
    v = rng.choice(["dtdy", "dtdy", "dsdx"])
    v2 = v if rng.random() < .9 else "other"
    c = rng.choice(["hires != 0", "c", "dsdx > 1", "x"])
    a1 = f"{v} = {rng.choice(NUMS)};"
    a2 = f"{v2} = {rng.choice(NUMS)};"
    if rng.random() < .4:
        a1, a2 = "{ " + a1 + " }", "{ " + a2 + " }"
    return f"{w} = {rng.choice(NUMS)};{rng.choice(['', ' ', chr(10) + '  '])}if ({c}) {a1} else {a2}"


def function(rng, name):
    body = []
    for _ in range(rng.randint(1, 5)):
        body.append(rng.choice([pick, scale, scale, stmt_if, stmt_if, lambda r: "x = 1;", lambda r: "} {" if r.random() < .05 else common.c_text(r, 3)])(rng))
    return "void %s(void) {\n  %s\n  %s\n}\n" % (name, "\n  ".join(body), rng.choice(["return;", "use(dsdx, u, dtdy);", ""]))


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if rng.random() < .9 and not any(f" {name}(" in p for p in parts):
        parts.append(function(rng, name))
    rng.shuffle(parts)
    return ["\n".join(parts), name]


FUNCTIONS = {"arm_constant_pair.variants": variants}
