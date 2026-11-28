"""Generators for measured_global_rebase (tests/module_diff.py): a function that rebases a byte pointer set from one global
by a constant (`dest = (s32 *)(base + 0x10);`), assembly rows with a `lui/addiu/lb -0x10` evidence triple, and a table of
measured addresses (WRAPPERS gives the Python the callable it takes)."""
from . import common

GLOBALS = ["D_80100000", "D_80101000", "D_80102000", "gRecord"]


def variants(rng):
    origin, target, other = rng.sample(GLOBALS, 3)
    distance = rng.choice([0x10, 0x20, 0x3C, 8])
    base_addr = rng.choice([0x80100000, 0x80200000])
    table = [[origin, base_addr], [target, base_addr + (distance if rng.random() < .85 else distance + 4)], [other, base_addr + 0x100]]
    if rng.random() < .1:
        table.pop(rng.randint(0, 2))
    decl_lines = [f"extern {rng.choice(['u8', 's32', 'char'])} {g};" for g in (origin, target, other)]
    in_header = rng.random() < .5
    carrier = rng.choice(["carry", "n", "i"])
    byte = rng.choice(["u8", "char", "s8", "unsigned char", "u8", "char", "s32"])
    inner_init = rng.choice([f"    {carrier} = 0;\n", f"    {carrier} = 1;\n", f"    {carrier} = 0;\n", f"    {carrier} = 2;\n"])
    body = (f"    {byte} *base;\n    s32 {carrier};\n    s32 *dest;\n    s32 x;\n{inner_init}"
            + f"    base = &{origin};\n"
            + rng.choice(["", "", "    x = 3;\n", "    x = *base;\n"])
            + f"    dest = {rng.choice(['(s32 *)', '(u32 *)', '(int *)'])}(base + {rng.choice([hex(distance)] * 6 + [str(distance), hex(distance + 4)])});\n"
            + rng.choice(["", "    x = *(base);\n", "    g(base);\n", "    x = ( * base );\n"]))
    if rng.random() < .05:
        body = body.replace("    base = &", "    {\n    base = &") + "    }\n"
    src = ("" if in_header else "\n".join(decl_lines) + "\n") + "void func_80001000(void) {\n" + body + "}\n"
    header = "\n".join(decl_lines) if in_header else ""
    rows = []
    reg = rng.choice(["$a0", "$v0", "$t1"])
    for i in range(rng.randint(1, 3)):
        sym = rng.choice([target] * 6 + [other, origin])
        off = rng.choice([hex(distance)] * 6 + [str(distance), hex(distance + 4)])
        text = (f"lui {reg}, %hi({sym})\naddiu {reg}, {reg}, %lo({sym})\n{rng.choice(['lb', 'lbu'])} $t0, -{off}({reg})"
                if rng.random() < .85 else rng.choice(["nop", f"lui {reg}, %hi({sym})", ""]))
        rows += [[len(rows), line] for line in text.split("\n")]  # one instruction per row: BASE_PAIR spans three rows
    if rng.random() < .1:
        rows += [[len(rows), line] for line in (f"  lui  {reg},   %hi({target})", f"addiu {reg},{reg},%lo({target})", f"lb $t0,  -{hex(distance)}({reg})")]
    return [src, rng.choice(["func_80001000"] * 12 + ["missing"]), header, rows, table, rng.random() < .93]


def python(source, name, header, rows, table, has_resolve):
    from decomprepair import measured_global_rebase
    resolve = dict(table).get if has_resolve else None
    return measured_global_rebase.variants(source, name, header, rows, resolve=resolve)


FUNCTIONS = {"measured_global_rebase.variants": variants}
WRAPPERS = {"measured_global_rebase.variants": python}
