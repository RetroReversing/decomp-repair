"""Generators for measured_kmc_call_stores (tests/module_diff.py): measured rows (14 or 19) around a published-pointer load or a staged
call halfword, with the C source that matches them. `resolve` is a name -> address table on the wire; the WRAPPER hands its `.get`."""

PUBLISH_T = ["lw $a0, {field}($s0)", "lui $at, %hi({dest})", "sw $s0, %lo({dest})($at)", "jal {call}", "nop", "move $v0, $s0"]
YIELD_T = ["lui $v1, %hi({owner})", "lw $v1, %lo({owner})($v1)", "lui $a0, %hi({queue})", "addiu $a0, $a0, %lo({queue})",
           "addiu $a1, $zero, {value}", "move $s0, $v0", "jal {call}", "sh $a1, {offset}($v1)", "jal {restore}", "move $a0, $s0"]


def pad_to(rng, core):
    n = rng.choice([14, 14, 19]) if rng.random() < .93 else rng.choice([13, 15])
    return [(" ", "addu $t0, $t1, $t2", "addu $t0, $t1, $t2")] * max(0, n - len(core)) + core


def publish(rng):
    f = dict(field=rng.choice(["4", "8", "12"]), dest="gQueue", call="enqueue", owner="gOwner")
    lines = [t.format(**f) for t in PUBLISH_T]
    load = lines[0]
    core = [("r", load, ""), (" ", lines[1], lines[1]), (" ", lines[2], lines[2]), (" ", lines[3], lines[3]), ("r", "nop", load), (" ", lines[5], lines[5])]
    rows = pad_to(rng, core)
    src = (f"void *{rng.choice(['entry', 'entry', 'other'])}(void *arg0) {{\n    M2C_FIELD(&gOwner, void **, {rng.choice(['0x10', '16', '0x10', '8', '010'])}) = arg0;\n"
           f"    enqueue(M2C_FIELD(arg0, s32 *, {f['field']}));\n    return arg0;\n}}\n")
    if rng.random() < .1:
        src = src.replace("arg0", "arg1", 1)
    if rng.random() < .08:
        src = src.replace("enqueue(", "other(", 1)
    return src, rows, f


def stage(rng):
    f = dict(owner="gOwner", queue="gQueue", value=rng.choice(["3", "5", "255"]), call="stage", restore="restore", offset=rng.choice(["4", "8"]))
    lines = [t.format(**f) for t in YIELD_T]
    store = f"sh $a1, {f['offset']}($v1)"
    same = lambda i: (" ", lines[i], lines[i])
    core = [same(0), same(1), same(2), same(3), same(4), same(5), ("r", "", store), same(6), ("r", store, lines[4]), same(8), same(9)]
    rows = pad_to(rng, core)
    off = f["offset"] if rng.random() < .9 else "12"
    val = f["value"] if rng.random() < .9 else "7"
    src = (f"void {rng.choice(['entry', 'entry', 'other'])}(void) {{\n    s32 saved;\n    saved = save();\n    M2C_FIELD(gOwner, s16 *, {off}) = {val};\n"
           f"    stage(&gQueue, {val});\n    restore(saved);\n}}\n")
    return src, rows, f


def args(rng):
    src, rows, f = publish(rng) if rng.random() < .5 else stage(rng)
    if rng.random() < .08:
        rows = rows[:-1]
    if rng.random() < .05:
        rows[0] = ("r", rows[0][1], rows[0][2])
    table = {"gOwner": 0x1000, "gQueue": 0x1010}
    q = rng.random()
    if q < .08:
        table = None
    elif q < .14:
        table["gQueue"] = 0x1014
    header = rng.choice(["", "", "", "int __repair_publish_field;"])
    if rng.random() < .15:
        table = table and {"gOwner": 0x1000, "gQueue": 0x1010}
    return [src, rng.choice(["entry"] * 9 + ["other"]), header, [list(r) for r in rows], table]


def python(source, name, header, rows, table):
    from decomprepair.measured_kmc_call_stores import variants as v
    return v(source, name, header, [tuple(r) for r in rows], table.get if table is not None else None)


WRAPPERS = {"measured_kmc_call_stores.variants": python}
FUNCTIONS = {"measured_kmc_call_stores.variants": args}
