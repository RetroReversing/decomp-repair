"""Generators for c_scan (tests/module_diff.py): blanked C text with loops, switches and braces."""
from . import common
from decomprepair import csource

LOOPS = ["for (i = 0; i < 4; i++)", "while (var_a1 != 0)", "do", "for (;;)", "if (temp_v0)", "else", "switch (arg0)", "while (1)", "for (i = 0;\n i < 4; i++)"]
BODY = ["continue;", "break;", "temp_v0 = D_80002000;", "func_80001240(arg0, sp10);", "continue ;", "my_break = 1;", "breaks();", "x = a ? b : c;", "return;",
        "(continue);", "foo(break);"]


def clean_text(rng, depth=0):
    parts = []
    for _ in range(rng.randint(0, 5)):
        r = rng.random()
        if r < .35 and depth < 4:
            parts.append(f"{rng.choice(LOOPS)} {{\n{clean_text(rng, depth + 1)}\n}}")
        elif r < .45:
            parts.append(f"{rng.choice(LOOPS)} {{ }}")
        else:
            parts.append(rng.choice(BODY))
    return "\n".join(parts)


def text(rng):
    t = clean_text(rng) if rng.random() < .85 else common.c_text(rng, 14)
    return csource._blank(t)


def pos(rng, t, extra=2):
    return rng.randint(0, len(t) + extra)


def bracket_pos(rng, t, chars):
    ps = [i for i, c in enumerate(t) if c in chars]
    return rng.choice(ps) if ps and rng.random() < .85 else pos(rng, t)


def close(rng):
    t = text(rng)
    l, r = rng.choice([("{", "}"), ("{", "}"), ("(", ")"), ("[", "]"), ("ab", "}"), ("{", "{"), ("", "}")])
    return [t, bracket_pos(rng, t, l or "{"), l, r]


def enclosing(rng):
    t = text(rng)
    return [t, rng.choice([pos(rng, t, 0), pos(rng, t, 0), pos(rng, t, 3)]), rng.choice([0, 0, rng.randint(0, len(t) + 1)])]


def header_before(rng):
    t = text(rng)
    return [t, bracket_pos(rng, t, "{") if rng.random() < .9 else pos(rng, t, 2)]


def own(rng):
    t = text(rng)
    lo = rng.choice([0, 0, rng.randint(0, len(t))])
    hi = rng.choice([len(t), len(t), rng.randint(lo, len(t))])
    return [t, lo, hi, rng.choice(["continue", "break", "break", "continue", "ab"])]


def opens(rng):
    return [rng.choice(LOOPS) + rng.choice(["", " ", "\n", "  "]) , rng.choice(["break", "continue"])]


def normal(rng):
    return [common.c_text(rng, 10) + rng.choice(["", " \x0b\x1c  ", "\n"])]


FUNCTIONS = {"c_scan._close": close, "c_scan._enclosing_block": enclosing, "c_scan._header_before": header_before,
             "c_scan._own_loop_statements": own, "c_scan._header_opens_loop": opens, "c_scan.normal": normal}
