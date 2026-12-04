"""Generators for operand_read_helper (tests/module_diff.py): script-op handlers with one to five operand reads (the plain
`idx = E; if (flag) { a = fetch(p, idx & 0xFF); } else { idx &= M; if (idx < N) { a = regs[idx]; } else { a = tbl[idx]; } }` ladder,
or the saved best's scaffold with a `value` carrier, a `code` copy and a one-shot loop) followed by `switch (op)` with
non-zero cases, and the mutations that make each function refuse or Python raise (suffixed case constants, mismatched names, goto)."""
NAME = "func_80001234"


def cond(rng, flag):
    return rng.choice([f"{flag} != 0", f"{flag} != 0", f"({flag}) != 0", flag, f"0xFF & ({flag})", f"({flag}) & 0xFF", f"{flag} == 0"])


def ladder(rng, result, idx, flag, mask, limit, op, callee, regs, tbl, scaffold, value):
    x1, x2, x3 = (value, value, value) if scaffold else (result, result, result)
    if rng.random() < .05:
        x2 = "other"
    ci = idx if rng.random() < .93 else "oops"
    if scaffold and rng.random() < .5:
        ci = "code"
    i2, i3, i4, i5 = idx, idx, idx, idx
    if rng.random() < .04:
        i4 = "q"
    n = rng.choice([str(limit), f"({limit})", f"({limit + 1} - 1)"]) if op == "<" else str(limit - 1)
    if op == "<=":
        n = rng.choice([str(limit - 1), f"({limit - 1})"])
    return (f"if ({cond(rng, flag)}) {{\n        {x1} = {callee}(p, {ci} & 0xFF);\n    }} else {{\n        {i2} &= {mask};\n"
            f"        if ({i3} {op} {n}) {{\n            {x2} = {regs}[{i4}];\n        }} else {{\n            {x3} = {tbl}[{i5}];\n        }}\n    }}")


def read(rng, result, idx, flag, scaffold):
    mask = rng.choice(["0xF", "0x1F", "15", "0xFF"])
    limit = rng.choice([16, 8, 16])
    args = (rng, result, idx, flag, mask, limit, rng.choice(["<", "<", "<="]), rng.choice(["fetch", "getReg"]),
            rng.choice(["regs", "p->regs", "g_regs"]), rng.choice(["tbl", "g_tbl", "p->tbl"]))
    if scaffold:
        code = rng.choice(["code", "code"])
        body = ladder(*args, True, "value")
        return (f"{{\n        s32 value;\n        u8 {code} = p->x >> 8;\n        {idx} = {'p->x >> 8' if rng.random() < .9 else 'p->y'};\n        do {{\n"
                f"    {body}\n        {result} = value;\n        }} while (0);\n    }}\n")
    return f"    {idx} = p->{rng.choice(['x', 'y'])} >> {rng.choice([8, 16])};\n    {ladder(*args, False, 'value')}\n"


def variants(rng):
    reads = rng.choice([1, 2, 2, 2, 3, 4, 5])
    scaffold = rng.random() < .3
    results = [rng.choice(["a", "b", "c", "a"]) for _ in range(reads)] if rng.random() < .3 else [["a", "b", "c", "d", "e"][i] for i in range(reads)]
    body = "".join(read(rng, r, rng.choice(["idx", "idx"] + (["ix"] if rng.random() < .2 else [])), rng.choice(["flag", "p->mode"]), scaffold and rng.random() < .8)
                   for r in results)
    arms = ""
    for k, value in enumerate(rng.sample(["0", "1", "2", "3", "0x10", "5", "7"], rng.randint(2, 4))):
        arms += f"    case {value}:\n        out = {rng.choice(['a', 'b'])} + {k};\n        break;\n"
    if rng.random() < .05:
        arms = arms.replace("case 2:", "case 2u:").replace("case 5:", "case 05:")
    extra = rng.choice([""] * 8 + ["    goto end;\n", "    asm(\"nop\");\n", "    read_operand = 1;\n"])
    types = rng.choice([["s32"] * 5] * 4 + [["u8", "s16", "s32", "s32", "s32"]])
    decl = "".join(f"    {t} {n};\n" for t, n in zip(types, ["a", "b", "c", "d", "e"]))
    if rng.random() < .1:
        decl = decl.replace("    s32 a;\n", "")
    ptr = rng.choice(["Seq *p", "Seq *p", "struct Seq *p", "register Seq *p", "int p"])
    src = (f"void {NAME}({ptr}, u8 flag, s32 op) {{\n{decl}    u16 idx;\n    u16 ix;\n    s32 out;\n{extra}{body}    switch (op) {{\n{arms}    }}\n}}\n")
    return [src, NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"operand_read_helper.variants": variants}
