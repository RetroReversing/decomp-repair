"""Generators for call_pair_order_load_sink (tests/module_diff.py): runs of writer/reader calls and sinkable loads."""
from .wave3_m_common import func

CALLEES = ["seg", "dist", "segmentClosestPoint", "distanceSquared3D", "foo", "bar"]
PTRS = ["out", "q", "p", "a", "rec"]
VARS = ["v", "d", "t", "w", "rec"]


def _call(rng, pair=None):
    f = pair or rng.choice(CALLEES)
    a = rng.choice(PTRS)
    res = rng.choice(["", "", rng.choice(VARS) + " = "])
    arg0 = rng.choice(["", "", "(s32 *) "])
    return f"    {res}{f}({arg0}{a}, {rng.choice(['b', 'p', '1'])});"


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 5)):
        k = rng.random()
        if k < .4:  # a writer then a reader of the same point, or the stale order
            a, f1, f2 = rng.choice(PTRS), rng.choice(CALLEES), rng.choice(CALLEES)
            r = rng.choice(VARS)
            w, rd = f"    {f1}({a}, x);", f"    {r} = {f2}({a}, p);"
            lines += [w, rd] if rng.random() < .5 else [rd, w]
        elif k < .75:  # a load sunk past a call to its use
            v = rng.choice(VARS)
            lines.append(rng.choice([f"    {v} = rec->verts;", f"    {v} = a->x + 4;", f"    {v} = {rng.choice(PTRS)};",
                                      f"    {v} = f({v});", f"    {v} = arr[i];"]))
            for _ in range(rng.randint(0, 2)):
                lines.append(_call(rng))
            lines.append(rng.choice([f"    x = {v} + 1;", f"    {v} = 0;", f"    g({v});", "    y = 2;", "    if (a) {", f"    {rng.choice(PTRS)} = 3;"]))
        else:
            lines.append(_call(rng))
    body = "\n".join(lines)
    name = "func_80001234" if rng.random() < .93 else "missing"
    return [func(rng, body), name]


FUNCTIONS = {"call_pair_order_load_sink.variants": variants}
