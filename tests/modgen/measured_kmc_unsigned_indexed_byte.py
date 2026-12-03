"""Generators for measured_kmc_unsigned_indexed_byte (tests/module_diff.py): `*(tbl + i) | 0xFF` reads, lbu/lb assembly rows and call setup assembly."""
from .wave3_m_common import func

SYMS = ["D_800B3022", "tbl", "gTable", "D_80001000"]
ARITY_SRC = "void put();\n"
ASM = ["/* 0 */ lui $a0, %hi(D_A)\n/* 4 */ addiu $a2, $zero, 0x8\n/* 8 */ jal put\n/* c */ nop\n",
       "/* 0 */ addiu $a0, $zero, 0x1\n/* 4 */ jal put\n/* 8 */ nop\n", "", "/* 0 */ jr $ra\n/* 4 */ nop\n"]


def variants(rng):
    sym = rng.choice(SYMS)
    idx = rng.choice(["i", "arg0", "var_a1", "idx"])
    num = rng.choice(["0xFF00", "0xff", "255", "0x80u", "7"])
    use = f"*({sym} + {idx}) | {num}"
    lines = [f"    x = {use};"]
    if rng.random() < .08:
        lines.append(f"    y = {use};")
    if rng.random() < .1:
        lines.append("    volatile int v = 0;")
    if rng.random() < .5:
        lines.append(rng.choice(["    put(D_A, D_B, 8);", "    put(1);", "    put();"]))
    src = func(rng, "\n".join(lines))
    ext_t = rng.choice(["char"] * 6 + ["u8", "int"])
    decl = f"extern {ext_t} {sym}[];" if rng.random() < .9 else f"extern {ext_t} {sym};"
    header = ""
    where = rng.random()
    if where < .5:
        src = decl + "\n" + src
    elif where < .9:
        header = decl
    if rng.random() < .7:
        src = ARITY_SRC + src
    sy = sym if rng.random() < .9 else "other"
    rows = []
    if rng.random() < .9:
        rows.append(["-" if rng.random() < .5 else "<", f"lbu $v0, %lo({sy})($at)", f"lb $v0, %lo({sy})($at)"])
    elif rng.random() < .5:
        rows.append([" ", f"lbu $v0, %lo({sy})($at)", f"lb $v0, %lo({sy})($at)"])
    rows.append([" ", "jr $ra", "jr $ra"])
    return [src, "func_80001234", header, rows, rng.choice(ASM)]


FUNCTIONS = {"measured_kmc_unsigned_indexed_byte.variants": variants}
