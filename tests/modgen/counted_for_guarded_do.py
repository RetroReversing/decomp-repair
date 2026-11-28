"""Generators for counted_for_guarded_do (tests/module_diff.py): braced counted `for` loops."""
from .wave3_m_common import func


def loop(rng, ind="    "):
    v = rng.choice(["j", "i", "k"])
    bound = rng.choice(["count", "n + 1", "tbl->len", "D_80001000", "f(x)", "a << 2", "a <= b", "(x)", "arr[3]"])
    step = rng.choice([f"{v}++", f"++{v}", f"{v} += 1", f"{v}--", f"{v} += 2"])
    init = rng.choice(["0", "0", "0", "1"])
    lt = rng.choice(["<", "<", "<", "<=", "<<"])
    body = [f"{ind}    g({v});"]
    if rng.random() < .15:
        body.append(f"{ind}    if (q) continue;")
    if rng.random() < .1:
        body.append(f"{ind}    /* continue */")
    if rng.random() < .3:
        body.append(f"{ind}    x += {v};  ")
    sp = rng.choice([" ", "", "  "])
    return f"{ind}for ({v}{sp}={sp}{init}; {v} {lt} {bound}; {step}) {{\n" + "\n".join(body) + f"\n{ind}}}"


def variants(rng):
    parts = []
    for _ in range(rng.randint(1, 3)):
        l = loop(rng)
        r = rng.random()
        if r < .15:
            l = "    if (c)\n" + l
        elif r < .25:
            l = "    else\n" + l
        elif r < .4:
            l = "    while (m) {\n" + l + "\n    }"
        elif r < .5:
            l = "    x = 1;\n" + l
        parts.append(l)
    return [func(rng, "\n".join(parts)), "func_80001234" if rng.random() < .95 else "nothere"]


FUNCTIONS = {"counted_for_guarded_do.variants": variants}
