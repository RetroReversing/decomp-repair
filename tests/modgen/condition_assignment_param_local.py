"""Generators for condition_assignment_param_local (tests/module_diff.py): clamp conditions `if (p < (v = E)) { v = (s32) p; }`
with the spellings the module reads and the near misses (other arm, taken local name, comments, indentation)."""
from . import common

NAMES = ["func_80001234", "f", "g"]
EXPR = ["func_80002000(arg0)", "M2C_FIELD(arg0, s32 *, 0x10)", "a + b", "(s32) (arg1 * 3)", "x[2]", "foo(bar(1), 2)", "", "q"]


def stmt(rng):
    p = rng.choice(["arg2", "arg1", "p"])
    v = rng.choice(["var_a0", "v", "var_v0"])
    op = rng.choice(["<", ">", "<=", ">="])
    e = rng.choice(EXPR)
    arm = rng.choice([f"{v} = {p};", f"{v} = (s32) {p};", f"{v} = ( s32 ) {p} ;", f"{v} = 0;", f"{v} = {p}; x = 1;", f"{v} = (s16) {p};"])
    sp = rng.choice(["", " ", "  "])
    cond = rng.choice([f"if ({p} {op} ({v} = {e}))", f"if ({p}{op}({v}={e}))", f"if ({p} {op} ( {v} = {e} ) )", f"if ({p} {op} {v} = {e})", f"if ({p} {op} ({v} = {e}{sp}))"])
    brace = rng.choice([" {", "{", "\n    {"])
    return f"{cond}{brace}\n        {arm}\n    }}"


def source(rng, name):
    lines = ["    s32 var_a0;", "    s32 v;", "    s32 var_v0;"]
    if rng.random() < .3:
        lines.append("    s32 arg2c;")
    body = []
    for _ in range(rng.randint(1, 3)):
        k = rng.random()
        if k < .7:
            body.append(rng.choice(["    ", "\t", "  ", ""]) + stmt(rng))
        elif k < .8:
            body.append("    /* if (arg2 < (var_a0 = 1)) { var_a0 = arg2; } */")
        elif k < .9:
            body.append("    " + common.c_text(rng, 5))
        else:
            body.append("    " + rng.choice(["arg2c = 1;", "x = \n", " \n"]))
    head = f"s32 {name}(s32 arg0, s32 arg1, s16 arg2) {{" if rng.random() < .95 else f"s32 {name}(s32 arg0)\n"
    decl = "\n".join(lines) if rng.random() < .9 else ""
    return head + "\n" + decl + "\n" + "\n".join(body) + "\n    return var_a0;\n}\n"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name), name if rng.random() < .93 else "nope"]


FUNCTIONS = {"condition_assignment_param_local.variants": args}
