"""Generators for guarded_sentinel_while: guarded do-whiles with the same test (plain, prefix and first-test shapes), with spoilers."""
from . import common

NAME = "walk"


def pick(rng, good, bad, p=.85):
    return rng.choice(good) if rng.random() < p else rng.choice(bad)


def plain(rng, k):
    c = rng.choice(["idx != 0xFF", "idx != 0xFF", "p->next != 0", "*s != 0"])
    q = pick(rng, [c], [c.replace("0", "1"), "check(idx) != 0", "(idx = idx) != 0xFF"], .8)
    pre = rng.choice(["P && ", ""]) if rng.random() < .4 else ""
    body = pick(rng, ["count += idx; idx = next[idx];", "count -= idx;\n      idx = next[idx];"],
                ["again: count += idx;", "if (x) goto out; idx = next[idx];", "switch (x) { case 1: break; }"], .85)
    braced = rng.random() < .6
    tail = pick(rng, [""], ["\n  else count = 0;"], .9)
    if braced:
        return f"  if ({pre}{c}) {{\n    do {{ {body} }} while ({q});\n  }}{tail}\n"
    return f"  if ({pre}{c})\n    do {{ {body} }} while ({q});{tail}\n"


def first(rng, k):
    g = rng.choice(["G", "a && b"])
    t0 = rng.choice(["t[8] == 0", "t[8] == 0", "t[i + 8] == 0"])
    t1 = pick(rng, ["t[8 + i] == 0", "t[8 + i] == 0"], ["t[9 + i] == 0", "t[8 + i] == 1"], .8)
    bound = pick(rng, ["i < 4", "i < 16", "i < 1"], ["i < 0", "i <= 4", "j < 4"], .85)
    rep = pick(rng, ["x = y;", "x = y; z = w;"], ["x = y + 1;", "q = r;"], .8)
    before = pick(rng, [rep, "x = y; z = w;"], ["foo();", ""], .8)
    return (f"  {before}\n  if ({g} && {t0}) {{ i = 0; do {{ t[8 + i] = 1; i++; }} while ({t1} && {bound}); {rep} }}"
            f"{pick(rng, [''], [' else { z = 1; }'], .9)}\n")


def args(rng):
    parts = []
    for _ in range(rng.randint(1, 3)):
        parts.append(rng.choice([plain, plain, first])(rng, 0))
    if rng.random() < .3 and len(parts) < 3:
        # nested pair
        parts.append("  if (idx != 0xFF) {\n    do {\n      if (idx != 0xFF) do { idx = next[idx]; } while (idx != 0xFF);\n      idx = next[idx];\n    } while (idx != 0xFF);\n  }\n")
    src = f"s32 {NAME}(s32 pos)\n{{\n  s32 idx;\n  s32 count = 0;\n" + "".join(parts) + "  return count;\n}\n"
    if rng.random() < .1:
        src += common.c_text(rng, 6)
    a = [src, rng.choice([NAME] * 20 + ["zz"])]
    if rng.random() < .5:
        a.append(rng.choice(["", "typedef int s32;"]))
    return a


FUNCTIONS = {"guarded_sentinel_while.variants": args}
