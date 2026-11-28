"""Generators for join_skip_width_conflict (tests/module_diff.py): a command loop whose default skips the result copy."""
import random
from . import common


def arm(rng, result, flag):
    t = rng.choice(["a && (t = p->x, RES = 0, t != 0)", "(t = q, RES = 0, t)", "a", "x(RES = 0, 1)", "RES = 0, b"]).replace("RES", result)
    els = rng.choice([" else { goto release; }", "", " else {\n                goto release;\n            }"])
    tail = rng.choice(["break;", "break;", "break;", "return;"])
    return (f"        case {rng.randint(1, 30)}:\n            if ({t}) {{\n                work();\n            }}{els}\n            {tail}")


def variants(rng):
    flag, result = rng.choice([("done", "result"), ("d", "r"), ("f", "res")])
    rt = rng.choice(["u8", "s8", "unsigned char", "char", "s32", "int", "u16", "unsigned int"])
    ft = rng.choice(["s32", "u32", "int", "unsigned int", "long", "u8", "short"])
    decls = []
    if rng.random() < .9:
        decls.append(f"    {rt} {result};")
    if rng.random() < .9:
        decls.append(f"    {ft} {flag};")
    if rng.random() < .1:
        decls.append(f"    {ft} {flag};")
    arms = "\n".join(arm(rng, result, flag) for _ in range(rng.randint(0, 4)))
    test = rng.choice([f"if ({flag} & 0xFF) break;", f"if (({flag}) & 0xFF) break;", f"if ({flag}) break;", "if (z) break;"])
    skip = (f"        default:\n            {flag} = 0;\n            goto test;\n    }}\n    {flag if rng.random() < .1 else flag} = {result};\n    test:\n    {test}\n")
    if rng.random() < .1:
        skip = skip.replace("goto test", "goto other")
    body = "\n".join(decls) + f"\n    switch (op) {{\n{arms}\n" + skip
    if rng.random() < .2:
        body = body.replace("= " + result + ";", "= " + result + " ;")
    return ["void func_80001000(void) {\n" + body + "}\n", "func_80001000"]


FUNCTIONS = {"join_skip_width_conflict.variants": variants}
