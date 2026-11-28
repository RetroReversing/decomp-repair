"""Generators for captured_control_repairs (tests/module_diff.py): scalar swap, pointer chase, terminal guard and member store replay."""
from . import common


def swap(rng):
    n = rng.choice(["a", "b", "x"]), rng.choice(["c", "y"])
    v = lambda: rng.choice(["1", "-2", "0x10", "7u", "a", "c", "b", "y", "x", "5"])
    decl = rng.choice(["    s32 a;\n    s32 c;\n    s32 b;\n    s32 y;\n    s32 x;\n", "    s32 a, c;\n    s32 b;\n    s32 y;\n    s32 x;\n", "    s32 a;\n    s32 c;\n"])
    body = f"    {n[0]} = {v()};\n    {n[1]} = {v()};\n"
    if rng.random() < .3:
        body = f"    g();\n    a = 3; c = 4;\n"
    return decl, body


def chase(rng):
    ch, cu = rng.choice([("chain", "cursor"), ("p", "q")])
    tcu = rng.choice(["u8", "void", "s32"])
    decl = f"    void *{ch};\n    {tcu} *{cu};\n"
    body = (f"    {cu} = h();\n    {ch} = *(void **)((u8 *){cu} + {rng.choice(['4', '0x8'])});\n    {ch} = *(void **){ch};\n    k({ch});\n")
    if rng.random() < .2:
        body += f"    k({cu});\n"
    if rng.random() < .15:
        body = body.replace(f"{ch} = *(void **){ch};", f"{ch} = *(s32 **){ch};")
    if rng.random() < .1:
        body = body.replace("{", "{\n", 1) if False else f"    k(&{cu});\n" + body
    return decl, body


def guard(rng):
    p = rng.choice(["p", "q"])
    decl = "    s32 flag;\n    s32 ret;\n"
    rv = rng.choice(["0", "1", "ret", "flag"])
    pre = rng.choice([f"    flag = ({p} == 0);\n", f"    ret = 1;\n", "", f"    flag = ({p} == 0);\n    ret = 1;\n"])
    cond = rng.choice([f"!{p}", f"{p} == 0", "flag != 0", f"! {p}", "flag"])
    arm = rng.choice(["        g();\n", "        g(); break;\n", "        x = 1;\n"])
    return decl, f"{pre}    if ({cond}) {{\n{arm}    }}\n    return {rv};\n"


def replay(rng):
    n = rng.randint(2, 5)
    fields = ["a", "b", "c", "d", "a"]
    ops = ["=", "=", "|=", "&="]
    lines = []
    for i in range(n):
        base = rng.choice(["p", "p", "p", "(&q)", "q"])
        lines.append(f"    {base}->{rng.choice(fields)} {rng.choice(ops)} {rng.choice(['1', 'v', 'w', '0x10', 'arg'])};")
        if rng.random() < .15:
            lines.append("    g();")
    return "    s32 v;\n", "\n".join(lines) + "\n"


def source(rng, name):
    parts = [rng.choice([swap, chase, guard, replay])(rng) for _ in range(rng.choice([1, 1, 2]))]
    decls = "".join(p[0] for p in parts)
    body = "".join(p[1] for p in parts)
    sig = rng.choice([f"s32 {name}(s32 arg, s32 w)", f"s32 {name}(void)", f"void {name}(s32 arg)"])
    if rng.random() < .05:
        body += "    asm(\"nop\");\n"
    return f"{sig} {{\n{decls}{body}}}\n"


def args(rng):
    name = rng.choice(["func_80001000", "f"])
    return [source(rng, name), name if rng.random() < .95 else "other"]


FUNCTIONS = {"captured_control_repairs.variants": args}
