"""Generators for measured_saved_global (tests/module_diff.py): the test's saved-pointer shape. `resolve` is a name -> address table (a dict on
the wire); the WRAPPER hands its `.get` to the Python's keyword-only `resolve`."""

TARGET = ["lui $v1, %hi({slot})", "lw $v1, %lo({slot})($v1)", "lui $at, %hi({slot})", "sw $v0, %lo({slot})($at)",
          "lui $at, %hi({saved})", "sw $v1, %lo({saved})($at)"]


def source(rng, base, new, saved, old, offset):
    mid = f"    M2C_FIELD(&{base}, M2C_UNK **, {offset}) = &{new};\n    {saved} = {old};\n    {old} = M2C_FIELD(&{base}, M2C_UNK **, {offset});\n"
    r = rng.random()
    if r < .06:
        mid = mid.replace(f"{old} = M2C_FIELD(&{base}", f"{old} = M2C_FIELD(&{new}")
    elif r < .1:
        mid = mid.replace(f"M2C_UNK **, {offset});\n", f"M2C_UNK **, {offset}); /* c */\n", 1)
    elif r < .13:
        mid = mid + mid
    tail = rng.choice(["    return 0;\n"] * 6 + [f"    use({old});\n    return 0;\n", "    goto out;\n"])
    decl = rng.choice([f"    M2C_UNK *{old};\n"] * 9 + [f"    M2C_UNK * {old};\n", f"    int {old};\n"])
    pre = rng.choice(["typedef int M2C_UNK;\n"] * 5 + [""])
    return pre + "s32 example(void) {\n" + decl + mid + tail + "}\n"


def variants(rng):
    slot = rng.choice(["slot", "D_80001020", "gSlot"])
    saved = rng.choice(["saved", "gSaved"])
    base = rng.choice(["base", "gBase"])
    new = rng.choice(["replacement", "r"])
    old = rng.choice(["old", "prev"])
    offset = rng.choice(["0x20", "32", "0x20", "0X20", "032"] if rng.random() < .1 else ["0x20", "32"])
    src = source(rng, base, new, saved, old, offset)
    target = [t.format(slot=slot, saved=saved) for t in TARGET]
    cand = target[2:]
    if rng.random() < .1:
        cand = target
    rows = [("r", target[i], cand[i - 2] if i >= 2 else "") for i in range(6)]
    r = rng.random()
    if r < .08:
        rows[3] = ("r", rows[3][1].replace("$v0", "$v1"), rows[3][2])
    elif r < .14:
        rows[5] = ("r", rows[5][1].replace(saved, slot), rows[5][2])
    elif r < .18:
        rows = [(m, a.replace("  ", " "), b) for m, a, b in rows]
    table = {base: 0x1000, slot: 0x1020}
    q = rng.random()
    if q < .08:
        table = None
    elif q < .15:
        table = {base: 0x1000}
    elif q < .2:
        table[slot] = 0x1021
    elif q < .25:
        table = {base: 0, slot: 0}
    header = rng.choice(["", "", "", f"extern int {slot};"])
    return [src, rng.choice(["example"] * 9 + ["other"]), header, rows, table]


def python(source, name, header, rows, table):
    from decomprepair.measured_saved_global import variants as v
    return v(source, name, header, rows, resolve=None if table is None else table.get)


WRAPPERS = {"measured_saved_global.variants": python}
FUNCTIONS = {"measured_saved_global.variants": variants}
