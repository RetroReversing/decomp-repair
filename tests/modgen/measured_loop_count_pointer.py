"""Generators for measured_loop_count_pointer (tests/module_diff.py): an m2c linked-list loop with a count read through a
state symbol, the matching assembly rows, flags and a table of measured addresses (WRAPPERS gives the Python the callable)."""


def args(rng):
    state = rng.choice(["D_state", "gState"])
    glob = rng.choice(["D_ptr", "gHead"])
    idx = rng.choice(["i", "var_s1"])
    node = rng.choice(["p", "var_s0"])
    off = rng.choice([0x10, 0x10, 0x20])
    count = rng.choice([28, 28, 0x20, 12])
    reg_i, reg_n = rng.choice([("$s1", "$s0"), ("$s2", "$s1"), ("$s1", "$s1")])
    field = f"M2C_FIELD(&{state}, void **, {hex(off)})"
    c_lit = rng.choice([hex(count), str(count)])
    count_expr = f"M2C_FIELD({field}, u16 *, {c_lit})"
    mask = rng.choice(["0xFF", "255", "0xFF", "0xFFu"])
    loop_inc = f"{idx} += 1;" if rng.random() > .1 else f"/*__repair_loop_weight*/__repair_rows: {{ do {{ do {{ {idx} += 1; }} while (0); }} while (0); }} if (0) goto __repair_rows;"
    pre = rng.choice(["", f"    x = {count_expr};\n", f"    x = {count_expr};\n", f"    y = {field};\n"])
    decls = f"    s32 {idx};\n    void *{node};\n"
    if rng.random() < .05:
        decls = f"    s32 {idx};\n"
    body = (f"{decls}{pre}    do {{\n        work({node});\n        {loop_inc}\n        {node} = M2C_FIELD({node}, void **, 0);\n    }} while ((u32) ({idx} & {mask}) < (u16) {count_expr});\n")
    if rng.random() < .1:
        body = body.replace(count_expr, "0", 1)
    defs = "typedef signed char s8;\ntypedef unsigned short u16;\ntypedef int s32;\ntypedef unsigned int u32;\ntypedef s32 M2C_UNK;\n"
    macro = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8*)(expr) + (offset)))\n"
    if rng.random() < .05:
        macro = macro.replace("+ (offset)", "- (offset)")
    ext = f"extern M2C_UNK {state};\n" if rng.random() > .05 else ""
    if rng.random() < .05:
        defs = defs.replace("typedef int s32;\n", "")
    src = defs + ext + macro + f"void f(void)\n{{\n{body}}}\n"
    header = rng.choice(["", ""] + [f"extern int {glob};"][:0])
    if rng.random() < .5:
        src, header = header, src  # the definitions live in the header
        src = f"void f(void)\n{{\n{body}}}\n"
        header = defs + ext + macro
    cnt = str(count) if rng.random() > .05 else str(count + 4)
    hexc = rng.choice([hex(count), str(count)]) if rng.random() < .5 else str(count)
    ri, rn = (reg_i, reg_n)
    target = [f"lui $v0, %hi({glob})", f"lw $v0, %lo({glob})($v0)", f"addiu {ri}, {ri}, 1", f"lhu $v1, {cnt}($v0)", f"lw {rn}, ({rn})", f"andi $v0, {ri}, 255", "sltu $v0, $v0, $v1"]
    cand = [f"addiu {ri}, {ri}, 1", f"lw {rn}, ({rn})", f"lui $v0, %hi({glob})", f"lw $v0, %lo({glob})($v0)", f"lhu $v1, {cnt}($v0)"]
    if rng.random() < .08:
        cand[0], cand[1] = cand[1], cand[0]
    if rng.random() < .05:
        target[2] = target[2].replace("addiu", "addu")
    rows = [[i, t, ""] for i, t in enumerate(target)] + [[len(target) + i, "", c] for i, c in enumerate(cand)]
    base = rng.choice([0x80100000, 0x80200000])
    table = [[state, base], [glob, base + (off if rng.random() > .08 else off + 4)]]
    if rng.random() < .05:
        table.pop(rng.randint(0, 1))
    flags = rng.choice([["-mgp32"], ["-mabi=32"], ["-mgp32", "-mips3"], ["-mgp32", "-mabi=eabi"], [], ["-mips2"]] + [["-mgp32"]] * 6)
    return [src, rng.choice(["f"] * 14 + ["g"]), header, rows, flags, table, rng.random() < .95]


def python(source, name, header, rows, flags, table, has_resolve):
    from decomprepair import measured_loop_count_pointer
    resolve = dict(table).get if has_resolve else None
    return measured_loop_count_pointer.variants(source, name, header, rows, flags, resolve)


FUNCTIONS = {"measured_loop_count_pointer.variants": args}
WRAPPERS = {"measured_loop_count_pointer.variants": python}
