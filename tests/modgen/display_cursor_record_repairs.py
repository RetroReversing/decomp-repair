"""Generators for display_cursor_record_repairs (tests/module_diff.py): m2c's display-list cursor draft."""


def raw(p, off, v):
    return f"*((s32 *) (((char *) {p}) + {off})) = {v};"


def args(rng):
    kind = rng.choice(["void * volatile", "void *", "s32 * volatile", "u8 *", "s32 *", "char *", "int *", "unsigned *", "float *"])
    cur = "sCursor"
    word = kind.startswith(("s32", "int", "unsigned"))
    unit = 4 if word else 1
    nlocals = rng.randint(2, 4)
    locs = ["a", "b", "c", "d"][:nlocals]
    lines = [f"    a = {cur};"]
    offsets = [0, 4, 8, 0xC]
    base = {"a": 0}
    n = rng.randint(2, 4)
    cmds = []
    for k in range(n):
        for w in range(2):
            p = rng.choice(["a", "a", "b"]) if "b" in locs else "a"
            cmds.append((k, w, p))
    seq = []
    for k, w, p in cmds:
        v = rng.choice(["0xE7000000", "0x300000", "0", "arg0", "0xE3000A01", "arg0 + 1"])
        off = 8 * k + 4 * w
        if p != "a":
            off = off - 0x10 if off >= 0x10 else off
        off_s = rng.choice([hex(off), str(off), f"0{off}" if rng.random() < .03 else str(off)])
        seq.append((k, raw(p, off_s, v)))
    if rng.random() < .3:
        rng.shuffle(seq)
    adv = [(k, f"{cur} = a + {hex((k + 1) * 8 // unit)};") for k in range(n)]
    if rng.random() < .3:
        adv[0] = (0, f"{cur} = a + 8;")
    merged = []
    for k in range(n):
        merged += [s for kk, s in seq if kk == k]
        if rng.random() < .85:
            merged.append(adv[k][1])
        if k == 1 and "b" in locs:
            merged.append(rng.choice(["b = a + 0x10;", "b = a + 0x20;", f"b = {cur} + 4;"]))
            merged.append(f"c = {cur};") if "c" in locs else None
    if rng.random() < .15:
        merged.insert(rng.randrange(len(merged)), rng.choice(["if (arg0) {", "}", "g();", "x = 1;"]))
    body = "\n".join("    " + m for m in merged)
    typedef = rng.choice(["", "", "typedef struct { s32 value; } Rec;\n", "typedef struct { u8 pad[4]; s32 value; } Rec;\n", "typedef struct { u8 pad[8]; u32 value; } Rec;\n"] * 8 + ["typedef struct { u8 pad[010]; u32 value; } Rec;\n"])
    if typedef and rng.random() < .6:
        body = body.replace("*((s32 *) (((char *) a) + 0))", "((Rec *) a)->value", 1).replace("*((s32 *) (((char *) a) + 0x4))", "(*((Rec *) a)).value", 1)
    decl = "".join(f"    void *{l};\n" for l in locs)
    src = typedef + f"extern {kind} {cur};\nvoid f(void *arg0)\n{{\n{decl}    a = {cur};\n{body}\n}}\n"
    if rng.random() < .05:
        src = "typedef int CursorRecord;\n" + src
    return [src.replace("    a = sCursor;\n    a = sCursor;", "    a = sCursor;"), rng.choice(["f"] * 20 + ["g"]), rng.choice(["", "", "int x;"]), rng.choice([2, 2, 2, 1, 3]),
            rng.choice([None, None, None, ["a"], ["a", "c"], ["z"]])]


FUNCTIONS = {"display_cursor_record_repairs.variants": args}
