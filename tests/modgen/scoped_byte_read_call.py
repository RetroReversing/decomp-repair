"""Generators for scoped_byte_read_call (tests/module_diff.py): `if (t[0] != 0) { call(); if (t[0] >= N) ...` with matching and broken evidence."""
import random
from . import common

TABLES = ["D_80001000", "g_flags", "tbl", "D_8002AB00", "x9"]


def source(rng, table):
    cmp_ = rng.choice([">=", "==", ">", ">=", "==", ">", "<"]) if rng.random() < .95 else "<"
    sec = table if rng.random() < .96 else rng.choice(TABLES)
    pre = rng.choice(["", "    s32 i;\n", "    foo();\n", "    {\n", "    s32 i;\n", "    {\n", "    s32 i;\n", "    if (a)\n"])
    call = rng.choice(["func_80001240(arg0);", "bar();", "baz(1, 2);", "x = 1;", "func_80001240(a[1]);"])
    suffix = rng.choice(["u", "", "U", "2"])
    body = f"    if ({table}[0] != 0) {{\n        {call}\n        if ({sec}[0] {cmp_} {rng.randint(0, 9)}{suffix}) {{\n            y = 1;\n        }}\n    }}\n"
    ext = rng.choice([f"extern u8 {table}[];\n"] * 16 + [f"extern u8 {table} [ ] ;\n", "", f"extern s8 {table}[];\n", f"extern u8 {table}[4];\n"])
    comment = rng.choice(["", "/* if (D_1[0] != 0) { f(); if (D_1[0] > 3) */\n", "// x\n"])
    tail = rng.choice(["", "__repair_byte_table"])
    return f"{ext}{comment}void foo(s32 arg0) {{\n{pre}{body}{tail and 'int ' + tail + ';'}}}\n"


def asm(rng, table):
    reg = rng.choice(["$s0", "$s1", "$s7", "$s3", "$s4", "$s5", "$s6", "$s2", "$s8", "$t0"])
    r2 = reg if rng.random() < .96 else "$s2"
    lbu1 = rng.choice(["0($s0)", "(" + reg + ")", "0x0(" + reg + ")"])
    gap = "".join(f"  addiu $t0, $t0, {i}\n" for i in range(rng.randint(0, 4) if rng.random() < .9 else 6))
    gap2 = "".join("  nop\n" for _ in range(rng.randint(0, 3) if rng.random() < .9 else 5))
    lines = [f"  lui {reg}, %hi({table})", f"  addiu {reg}, {r2}, %lo({table})",
             f"  lbu $v0, 0({reg})" if rng.random() < .96 else "  lbu $v0, 8(" + reg + ")", gap.rstrip("\n"), "  jal func_80001240", gap2.rstrip("\n"),
             f"  lbu $v1, 0({reg})  /* c */"]
    lines = [x for x in lines if x]
    return "/* 1 */ " + "\n".join(lines) + "\n"


def variants(rng):
    table = rng.choice(TABLES)
    src = source(rng, table)
    a = asm(rng, table if rng.random() < .97 else rng.choice(TABLES)) if rng.random() < .95 else ""
    arch = "mips" if rng.random() < .95 else "arm"
    name = "foo" if rng.random() < .95 else "bar"
    header = rng.choice(["", "", "extern u8 " + table + "[];\n", "#define " + table + " 3\n", "int __repair_byte_table;"])
    return [src, name, arch, a, header]


FUNCTIONS = {"scoped_byte_read_call.variants": variants}
