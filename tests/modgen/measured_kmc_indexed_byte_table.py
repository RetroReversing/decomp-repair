"""Generators for measured_kmc_indexed_byte_table (tests/module_diff.py): `*(&tbl + (i & 0xFF))` reads with the assembly rows."""
from .wave3_m_common import func

SYMS = ["D_800B3022", "tbl", "gTable", "D_80001000"]


def variants(rng):
    sym = rng.choice(SYMS)
    idx = rng.choice(["i", "arg0", "var_a1", "idx"])
    mask = rng.choice(["0xFF", "0xff", "0XFF", "0xFf"] * 4 + ["0xFFF", "0x7F"])
    use = f"*(&{sym} + ({idx} & {mask}))"
    lines = [f"    x = {use};"]
    if rng.random() < .08:
        lines.append(f"    y = {use};")
    if rng.random() < .1:
        lines.append(f"    volatile int v = 0;")
    if rng.random() < .1:
        lines.append(f"    z = *(&{sym} + ({idx} & 0xFF)) ;")
    src = func(rng, "\n".join(lines))
    ext_t = rng.choice(["s32", "u32", "M2C_UNK", "int"] * 5 + ["u8", "s16"])
    decl = f"extern {ext_t} {sym};"
    where = rng.random()
    header = ""
    if where < .5:
        src = decl + "\n" + src
    elif where < .9:
        header = decl
    sy = sym if rng.random() < .9 else "other"
    byte = f"lbu $v0, %lo({sy})($at)"
    word = f"lw $v0, %lo({sy})($at)"
    rows = []
    if rng.random() < .9:
        rows.append(["-" if rng.random() < .5 else "<", byte, word])
    elif rng.random() < .5:
        rows.append([" ", byte, word])
    if rng.random() < .9:
        r = rng.choice(["sll $a0, $a0, 2", "sll $v1,$v1,0x2", "sll $v1, $a0, 2", "sll $s0, $s0, 3"])
        rows.append([rng.choice(["+", ">"]), "" if rng.random() < .9 else "nop", r])
    rows.append([" ", "jr $ra", "jr $ra"])
    rng.shuffle(rows)
    return [src, "func_80001234", header, rows]


FUNCTIONS = {"measured_kmc_indexed_byte_table.variants": variants}
