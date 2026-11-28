"""Generators for measured_conditional_flag_owner (tests/module_diff.py): the shared conditional flag update. `resolve` is a name -> address
table (a dict on the wire); the WRAPPER hands its `.get` to the Python's keyword-only `resolve`."""

LOAD = ["lui $v1, %hi({sym})", "lw $v1, %lo({sym})($v1)", "lhu $v0, {f}($v1)"]
TSTORE = ["andi $v0, $v0, 0xFFFE", "sh $v0, {f}($v1)"]
CSTORE = ["andi $v1, $v0, 0xFFFE", "lui $v0, %hi({sym})", "lw $v0, %lo({sym})($v0)", "sh $v1, {f}($v0)"]


def source(rng, base, offset, field, guard_field, n):
    ref = f"M2C_FIELD(&{base}, void **, {offset})"
    hits = [ref] * n
    body = f"    if (arg != 0) {{\n        x = {hits[0]};\n"
    body += f"        if (M2C_FIELD({hits[0]}, u16 *, {guard_field}) & 1) {{\n            goto L;\n        }}\n    }}\n"
    body += f"    L: {hits[min(1, n - 1)]} = 1;\n"
    for h in hits[3:]:
        body += f"    y = {h};\n"
    if rng.random() < .06:
        body = body.replace("goto L;", "goto L;\n goto L;")
    if rng.random() < .05:
        body = body.replace("L:", "")
    if rng.random() < .05:
        body = body.replace("arg != 0", "arg == 3")
    if rng.random() < .05:
        body = "    volatile int v;\n" + body
    if rng.random() < .04:
        body = "#if 1\n" + body + "#endif\n"
    return "void example(int arg) {\n" + body + "}\n"


def variants(rng):
    sym = rng.choice(["flags", "D_80001020", "gFlag"])
    base = rng.choice(["base", "gBase"])
    offset = rng.choice(["0x20", "32", "0x20", "0X20", "032"] if rng.random() < .1 else ["0x20", "32"])
    field = rng.choice(["0x4", "4", "0x4", "8"])
    guard_field = field if rng.random() < .85 else rng.choice(["0x4", "4", "8", "0x04", "04"])
    n = 4 if rng.random() < .9 else rng.choice([3, 5])
    src = source(rng, base, offset, field, guard_field, n)
    target = [t.format(sym=sym, f=field) for t in LOAD + ["nop"] + LOAD + TSTORE]
    cand = [t.format(sym=sym, f=field) for t in CSTORE]
    r = rng.random()
    if r < .06:
        cand[1] = cand[1].replace(sym, "other")
        cand[2] = cand[2].replace(sym, "other")
    elif r < .1:
        cand[3] = cand[3].replace(field, "12")
    elif r < .14:
        target = target[:4] + target[7:]
    elif r < .17:
        target[4] = target[4].replace(sym, "other")
        target[5] = target[5].replace(sym, "other")
    rows = [("r", t, "") for t in target] + [("r", "", c) for c in cand]
    if rng.random() < .1:
        rows = [(m, a.replace(" ", "  "), b) for m, a, b in rows]
    table = {base: 0x1000, sym: 0x1000 + (0x20 if offset != "0X20" else 0x20)}
    q = rng.random()
    if q < .07:
        table = None
    elif q < .14:
        table = {base: 0x1000}
    elif q < .2:
        table[sym] = 0x1021
    header = rng.choice(["", "", "", "#define base 1", f"#define {base} 1", "int __repair_flag_owner;"])
    return [src, rng.choice(["example"] * 9 + ["other"]), header, rows, table]


def python(source, name, header, rows, table):
    from decomprepair.measured_conditional_flag_owner import variants as v
    return v(source, name, header, rows, resolve=None if table is None else table.get)


WRAPPERS = {"measured_conditional_flag_owner.variants": python}
FUNCTIONS = {"measured_conditional_flag_owner.variants": variants}
