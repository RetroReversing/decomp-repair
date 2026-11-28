"""Generators for accumulation_run_scope (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def run(rng, d):
    sp = rng.choice([" ", "", "\n    "])
    value = rng.choice(["font->glyphs[idx * 5 + 2] + font->extra", "a + b", "f(x)", "== 3", "=x", "g[0]"])
    lines = [f"{d}{sp}={sp}{value};"]
    for _ in range(rng.randint(1, 3)):
        tgt = rng.choice(["width", "total", "sum", "n"])
        src = d if rng.random() < .93 else "other"
        lines.append(f"{tgt} {rng.choice(['+=', '+=', '-=', '+'])} {src}{rng.choice([';', ' ;'])}")
    if rng.random() < .1:
        lines.insert(rng.randint(1, len(lines)), rng.choice(["break;", "return;", "case 1: x = 2;", "volatile int q;", f"{d}++;", f"{d} --;"]))
    return rng.choice(["\n    ", " ", "\n"]).join(lines)


def variants(rng):
    d = rng.choice(["adv", "tmp", "v"])
    body = []
    if rng.random() < .9:
        body.append(rng.choice([f"s32 {d};", f"unsigned int {d};", f"u32 {d};", f"  signed  short {d} ;", f"{d} = 0;"]))
    for _ in range(rng.randint(1, 3)):
        body.append(rng.choice(["", "do {", "{", "x = 1;", "if (c) {"]) + " " + run(rng, d))
        if rng.random() < .3:
            body.append("}")
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, "\n    ".join(body)), name, rng.choice(["", "int adv;"])]


FUNCTIONS = {"accumulation_run_scope.variants": variants}
