"""Generators for repeated_run_scopes (tests/module_diff.py): blocks that repeat a statement run."""
from .wave3_m_common import func

CALLS = ["spawn(0xFFFF, 0x5B);", "slot = get_slot();", "g(a, b);", "obj->x = 1;", "if (a) { h(); }", "return;", "x = 3;"]
OTHER = ["obj->f = 0xFF;", "y = 2;", "k(1);", "s32 t = 3;", "break;", "u8 *p;", "q = *w;", "#define M 1", "struct S s;", "t = 3;"]


def run(rng):
    out = [rng.choice(CALLS[:3])]
    for _ in range(rng.randint(0, 3)):
        out.append(rng.choice(OTHER if rng.random() < .35 else OTHER[:3] + ["z = 9;"]))
    return out


def variants(rng):
    anchor = run(rng)
    lines = []
    for _ in range(rng.randint(1, 4)):
        lines += [rng.choice(["    " + s for s in run(rng)]) for _ in range(rng.randint(0, 1))]
        lines += ["    " + s for s in anchor[:1]] + ["    " + rng.choice(OTHER[:3]) for _ in range(rng.randint(0, 2))]
        if rng.random() < .3:
            lines += ["    " + s for s in anchor[1:]]
    body = "\n".join(lines)
    if rng.random() < .3:
        body = "    if (c) {\n" + body + "\n    }\n    else {\n" + body + "\n    }"
    if rng.random() < .15:
        body = "    while (c) {\n" + body + "\n    }"
    if rng.random() < .1:
        body += "\n    {"
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "nothere"]


FUNCTIONS = {"repeated_run_scopes.variants": variants}
