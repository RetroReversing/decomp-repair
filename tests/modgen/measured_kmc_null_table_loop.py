"""Generators for measured_kmc_null_table_loop: the duplicated-increment null-table do/while loop and beql/bnez/j rows."""
NAMES = ["func_80001234", "clear_all"]
PERTURB = ["limit", "same", "decl", "asm", "macro", "nostmt", "callbrace", "zero", "esc", "norows", "hexlimit", "idxmacro"]


def source(rng, name, p):
    idx, table, value, obj, call = "i", "tbl", "val", "o", "release"
    if p == "same":
        value = "tbl"
    limit = {"limit": "0", "zero": "0x80000000", "hexlimit": "0x10"}.get(p, rng.choice(["8", "16"]))
    decl = "u32" if p == "decl" else "s32"
    pre = "if (c) " if p == "nostmt" else ""
    macro = "#define i 3\n" if p == "idxmacro" else ("#define release other\n" if p == "macro" else "")
    asm = "    asm(\"nop\");\n" if p == "asm" else ""
    esc = "    use(&i);\n" if p == "esc" else ""
    cb = f"    {call}(x) {{\n    }}\n" if p == "callbrace" else ""
    loop = (f"{pre}{idx} = 0;\n    do {{\n        {table} = M2C_FIELD({obj}, s32 *, 4);\n        if ({table} == 0) {{\n"
            f"            {idx} += 1;\n        }} else {{\n            {value} = M2C_FIELD((({idx} * 4) + {table}), s32 *, 8);\n"
            f"            {idx} += 1;\n            if ({value} != 0) {{\n                {call}({value});\n            }}\n        }}\n"
            f"    }} while ({idx} < {limit});")
    return (f"{macro}void {name}(void *o, s32 c) {{\n    {decl} i;\n    s32 tbl;\n    s32 val;\n{asm}{esc}    {loop}\n{cb}}}\n")


def rows(rng, p):
    left = ["lw $t0, 4($a0)", "beql $t0, $zero, 0x20", "addiu $t1, $t1, 1", "jr $ra"]
    right = ["lw $t0, 4($a0)", "bnez $t0, 0x20", "j 0x80001000", "jr $ra"]
    if p == "norows":
        left = ["nop"] * 4
    return [(rng.choice(["r", " "]), l, r) for l, r in zip(left, right)]


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB + [None] * 12)
    return [source(rng, name, p), name if rng.random() < .97 else "zz", "", rows(rng, p)]


FUNCTIONS = {"measured_kmc_null_table_loop.variants": args}
