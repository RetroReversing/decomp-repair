"""Generators for joined_call_arm_split (tests/module_diff.py)."""
from . import common


def pick(rng, local, first):
    cond = rng.choice(["mode != 0", "mode == 0", "mode", "a < b", "!x", "mode  ==  1", "f(x) > 2", "a && b", "p->q != NULL"])
    a = rng.choice(["first", "tableA", "&g[1]", "0", "x + 1", "a == b", "q = 3"])
    b = rng.choice(["second", "tableB", "&g[2]", "1", "y"])
    callee = rng.choice(["apply", "osViSetMode", "h"])
    arg = rng.choice(["{v}", "{v}", "{v}", "1, {v}", "{v}, {v}", "z"]).format(v=local)
    res = rng.choice(["", "", "t = ", "res="])
    nl = rng.choice(["\n", "\n  ", " "])
    ob = rng.choice(["{", "{\n    ", " {"])
    return (f"if ({cond}){nl}{ob}{local} = {a};{nl}}}{nl}else{nl}{{ {local} = {b}; }}{nl}{res}{callee}({arg});")


def variants(rng):
    n = rng.choice([1, 1, 2, 2, 3, 4, 5])
    locs = ["var_a0", "var_a0_2", "var_a0_3", "var_a0_4", "var_a0_5"][:n]
    decls = [rng.choice(["  char *%s;", "  s32 %s;", "  u8 %s ;", "  %s;", "  int x, *%s;"]) % l for l in locs if rng.random() < .93]
    body = []
    for l in locs:
        pre = rng.choice([";", "{", "}", ""]) if rng.random() < .15 else ""
        body.append(pre + pick(rng, l, True))
        if rng.random() < .15:
            body.append(rng.choice([f"use({l});", f"{l}++;", "return 1;", "x = 1;"]))
    if rng.random() < .06:
        body.append(rng.choice(["asm(\"nop\");", "# define X", "setjmp(b);"]))
    if rng.random() < .1:
        body.append(common.c_text(rng, 4))
    src = "s32 f(s32 mode, s32 wide)\n{\n" + "\n".join(decls) + "\n  " + "\n  ".join(body) + "\n  return 0;\n}\n"
    if rng.random() < .05:
        src = "int pre = 1;\n" + src
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"joined_call_arm_split.variants": variants}
