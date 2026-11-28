"""Generators for selected_argument_call_split (tests/module_diff.py): a pick `v = a; if (c) { v = b; }` then a call naming v."""
NAME = "run"

CONDS = ["flags & 0x1000", "p->f4 == 0", "x", "a < b && c", "*(s32 *)(p + 8) == 0x20"]
CALLS = ["idx = find({v}, &r, &g, &b);", "f({v}, q, 0, 0);", "{v}();", "r = g({v} + {v});", "h(1, {v});", "k(a, b);", "n = sizeof({v});"]
MIDS = ["", "", "sMax = 0x7C0; ", "tMax = sMax; ", "{v} = 3; ", "w = a; "]
LATER = ["", "", "", "z = {v};", "{v} = 9;", "if (c) { {v} = 4; } z = {v};", "{v} = {v} + 1;", "{v} = 5; foo({v});"]
AFTER = ["", "", "if (p == 0) { return; }\n  t = z;", "while (i) { x({v}); }"]


def variants(rng):
    v = rng.choice(["var_a0", "w", "v"])
    a, b = rng.sample(["arg0", "temp_s0", "0x10", "0x20", "q", "p->x"], 2)
    cond = rng.choice(CONDS)
    call = rng.choice(CALLS).replace("{v}", v)
    wrap = rng.random() < .25
    mid = rng.choice(MIDS).replace("{v}", v)
    if wrap:
        call = "do { " + call + " } while (0);"
    decl = f"  s32 {v};\n" if rng.random() < .7 else ""
    later = rng.choice(LATER).replace("{v}", v)
    after = rng.choice(AFTER).replace("{v}", v)
    body = f"{decl}  s32 z;\n  {'int i; ' if rng.random() < .2 else ''}{v} = {a};\n  if ({cond}) {{ {v} = {b}; }}\n  {mid}{call}\n  {later}\n  {after}\n"
    if rng.random() < .05:
        body = body.replace("z;", "z; asm(\"nop\");", 1)
    src = f"void {NAME}(s32 arg0, s32 *p)\n{{\n{body}}}\n"
    return [src, NAME]


FUNCTIONS = {"selected_argument_call_split.variants": variants}
