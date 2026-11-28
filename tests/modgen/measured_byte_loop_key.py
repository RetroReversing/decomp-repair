"""Generators for measured_byte_loop_key (tests/module_diff.py): the test's byte-loop shape with random single mutations.
`resolve` is a name -> address table on the wire; the WRAPPER hands its `.get` to the Python's `resolve` argument."""

T = ["lui $s4, %hi({key})", "addiu $s4, $s4, %lo({key})", "move $s1, $zero", "lui $v0, %hi({tbl})", "lw $v0, %lo({tbl})($v0)",
     "addu $v0, $s1, $v0", "lbu $v0, ($v0)", "bnel $v0, $s4, 100"]
C = ["move $s1, $zero", "lui $s4, %hi({key})", "addiu $s4, $s4, %lo({key})", "lui $v0, %hi({tbl})", "lw $v0, %lo({tbl})($v0)",
     "addu $v0, $s1, $v0", "lw $v0, ($v0)", "bnel $v0, $s4, 100"]


def variants(rng):
    key, tbl, state, idx, off = rng.choice(["key", "gKey"]), rng.choice(["table", "tbl"]), rng.choice(["state", "gs"]), \
        rng.choice(["i", "offset"]), rng.choice(["16", "0x10", "16u", "0X10"])
    decl = f"extern char {key}[];\n" if rng.random() > .08 else f"extern char {key};\n"
    init = f"    {idx} = 0;\n" if rng.random() > .08 else ""
    if rng.random() < .05:
        init += f"    {idx} = 0;\n"
    dec = f"    s32 {idx};\n" if rng.random() > .08 else f"    s16 {idx};\n"
    do = "do {" if rng.random() > .08 else "while (1) {"
    cmp_key = key if rng.random() > .06 else "other"
    typ = "s32" if rng.random() > .06 else "u8"
    word = rng.choice([""] * 14 + ["volatile "])
    src = (decl + f"extern s32 {state};\nvoid scan(s32 count) {{\n{dec}{init}    {do}\n"
           f"        if (*({typ} *)({idx} + M2C_FIELD(&{state}, s32 *, {off})) == {cmp_key}) consume(1);\n"
           f"        {idx} += 20;\n    }} while ({idx} < count);\n{word}}}\n")
    if rng.random() < .03:
        src += f"#define {idx} 3\n"
    t = [x.format(key=key, tbl=tbl) for x in T]
    c = [x.format(key=key, tbl=tbl) for x in C]
    r = rng.random()
    if r < .06:
        c[6] = "lbu $v0, ($v0)"
    elif r < .1:
        c[1] = c[1].replace(key, "zzz")
    elif r < .14:
        t[3] = t[3].replace("$v0", "$v1")
    rows = [("r", a, b) for a, b in zip(t, c)]
    if rng.random() < .05:
        rows = [(" ", a, a) for a in t]
    if rng.random() < .1:
        rows = [(m, a.replace(" ", "  "), b) for m, a, b in rows]
    table = {state: 100, tbl: 116}
    q = rng.random()
    if q < .06:
        table = None
    elif q < .12:
        table = {state: 100}
    elif q < .2:
        table[tbl] = 120
    flags = rng.choice([["-mgp32"]] * 8 + [["-mabi=32"], ["-mgp32", "-mgp64"], ["-mabi=n32", "-mabi=32"], [], None, ["-O2"]])
    header = rng.choice([""] * 12 + [f"#define {idx} 2", f"#define {key} k", f"extern int {tbl};"])
    return [src, rng.choice(["scan"] * 20 + ["nope"]), header, rows, flags, table]


def python(source, name, header, rows, flags, table):
    from decomprepair.measured_byte_loop_key import variants as v
    return v(source, name, header, rows, flags, None if table is None else table.get)


WRAPPERS = {"measured_byte_loop_key.variants": python}
FUNCTIONS = {"measured_byte_loop_key.variants": variants}
