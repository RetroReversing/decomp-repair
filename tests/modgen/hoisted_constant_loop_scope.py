"""Generators for hoisted_constant_loop_scope (tests/module_diff.py): do-while loops ending on a literal, `x += n;` runs before an
`if (x < GLOBAL)`, and dead temporaries."""


def args(rng):
    ind = "    "
    lit = rng.choice(["0xFFFF", "0xffffU", "1", "0", "0x0", "10", "0x00FF", "id2"])
    cmp_ = rng.choice(["!=", "==", "<"])
    loops = []
    for _ in range(rng.choice([0, 1, 1, 2])):
        loops.append(f"{ind}do {{\n{ind}    id = next(id);\n{ind}}} while ({rng.choice(['id', '(s32) id', 'id '])} {cmp_} {lit});")
    glob = rng.choice(["gLimit", "gMax", "gOther"])
    bump = ""
    if rng.random() < .8:
        run = "\n".join(f"{ind}{rng.choice(['count', 'other'])} += {rng.choice(['1', '0x2', '3'])};" for _ in range(rng.randint(1, 4)))
        cond = rng.choice(["count", "count", "other"]) + " " + rng.choice(["<", ">=", "!="]) + " " + rng.choice(["", "(s32) ", "(u32)"]) + glob
        bump = f"{run}\n{ind}if ({cond}) {{\n{ind}    done();\n{ind}}}"
    temps = []
    for n in ["t0", "t1", "t2"]:
        r = rng.random()
        t = rng.choice(["s32", "u32", "int", "s16", "unsigned int"])
        if r < .6:
            temps.append((n, t))
    decls = "\n".join(f"{ind}{t} {n};" for n, t in temps)
    uses = []
    for n, _ in temps:
        r = rng.random()
        if r < .5:
            uses.append(f"{ind}{n} = 3;")
        elif r < .7:
            uses.append(f"{ind}{n} = 3;\n{ind}return {n};")
        elif r < .8:
            uses.append(f"{ind}x = {n};")
    body = "\n".join(["    s32 id, count, other, x;", decls] + uses + loops + [bump])
    src = f"s32 f(s32 id2) {{\n{body}\n}}\n"
    header = rng.choice(["extern s32 gLimit;", "extern u32 gMax;", "extern int gOther;", "extern s16 gLimit;", "", "extern s32 gLimit;\nextern u32 gMax;"])
    if rng.random() < .3:
        src = "extern s32 gLimit;\nextern s32 gMax;\n" + src
    return [src, rng.choice(["f"] * 9 + ["g"]), header]


FUNCTIONS = {"hoisted_constant_loop_scope.variants": args}
