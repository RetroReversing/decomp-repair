"""Generators for measured_zero_record_pairs (tests/module_diff.py): the test's initializer shape; `resolve` is a name -> address table
(a dict on the wire) and the WRAPPER hands its `.get` to the Python's keyword-only `resolve`."""


def variants(rng):
    ptr = rng.choice(["head", "head", "list"])
    base = rng.choice(["base", "gb"])
    first, second = rng.choice([("first", "second"), ("lo", "hi")])
    rec = "__repair_record_" + ptr
    offs = rng.choice([("0x20", "0x24")] * 8 + [("32", "36"), ("0x20", "0x28"), ("032", "0x24")])
    slots = [("0x10", "0x14"), ("8", "0xc")]
    if rng.random() < .05:
        slots[1] = ("0x10", "0x14")
    if rng.random() < .03:
        slots[1] = ("010", "0x14")
    fields = ["void *field_0;", "void *field_4;", "int field_8;", "int field_C;", "int field_10;", "int field_14;"]
    if rng.random() < .1:
        fields[3] = "short field_C;"
    if rng.random() < .05:
        fields = fields[:5]
    if rng.random() < .05:
        fields.append("int bogus;")
    lines = [f"    M2C_FIELD(&{base}, s32 *, {offs[0]}) = 0;", f"    M2C_FIELD(&{base}, s32 *, {offs[1]}) = 0;"]
    for a, b in ([("field_10", "field_14"), ("field_8", "field_C")] if rng.random() < .9 else [("field_10", "field_14"), ("field_0", "field_4")]):
        lines.append(f"    (({rec}*){ptr})->{a} = 0;")
        lines.append(f"    (({rec}*){ptr})->{b} = 0;")
    if rng.random() < .1:
        lines.append(f"    (({rec}*){ptr})->field_14 = 0; (({rec}*){ptr})->field_14 = 0;")
    if rng.random() < .05:
        lines[0] += " /* c */"
    if rng.random() < .1:
        lines.reverse()
    decl = rng.choice([f"extern void *{ptr};"] * 8 + [f"extern volatile void *{ptr};", f"extern int *{ptr};"])
    src = f"{decl}\nextern int {base};\ntypedef struct {{ {' '.join(fields)} }} {rec};\nvoid init(void) {{\n" + "\n".join(lines) + "\n}\n"
    target = [f"lui $v0, %hi({ptr})", f"lw $v0, %lo({ptr})($v0)", "move $a0, $zero", "move $a1, $zero", f"lui $at, %hi({first})", f"sw $a0, %lo({first})($at)",
              f"lui $at, %hi({second})", f"sw $a1, %lo({second})($at)", "sw $a0, 0x10($v0)", "sw $a1, 0x14($v0)",
              f"sw $a0, {slots[1][0]}($v0)", f"sw $a1, {slots[1][1]}($v0)"]
    cand = [x if i < 2 else "nop" for i, x in enumerate(target)]
    r = rng.random()
    if r < .06:
        cand[2] = "move $a0, $zero"
        cand[3] = "move $a1, $zero"
    elif r < .1:
        cand[1] = "lw $v0, 4($v0)"
    rows = [("r", t, c) for t, c in zip(target, cand)]
    if rng.random() < .05:
        rows = [("r", t.replace(" ", "  "), c) for t, c, in zip(target, cand)]
    table = {base: 0x1000, first: 0x1020, second: 0x1024}
    q = rng.random()
    if q < .06:
        table = None
    elif q < .1:
        table[second] = 0x1028
    elif q < .14:
        del table[base]
    elif q < .17:
        table[first] = 0x1021
    return [src, rng.choice(["init"] * 9 + ["other"]), "", rows, table]


def python(source, name, header, rows, table):
    from decomprepair.measured_zero_record_pairs import variants as v
    return v(source, name, header, rows, resolve=None if table is None else table.get)


WRAPPERS = {"measured_zero_record_pairs.variants": python}
FUNCTIONS = {"measured_zero_record_pairs.variants": variants}
