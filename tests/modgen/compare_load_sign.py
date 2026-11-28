"""Generators for compare_load_sign (tests/module_diff.py): halfword/byte reads next to compares and target assembly with lh/lhu/lb/lbu loads."""

OPS = ["lh $v0, 0x10($a0)", "lhu $v0, 0x10($a0)", "lb $t0, 0($a1)", "lbu $t0, 4($a1)", "lw $v0, 0($a0)", "sltu $v0, $v1, $a0", "nop", "lhu\t$a2,0(a0)"]
TYPES = ["u16", "s16", "u8", "s8", "u32"]


def read(rng):
    t = rng.choice(TYPES)
    if rng.random() < .5:
        form = rng.choice([f"*({t} *)(arg0 + {rng.choice(['0x270', 'i * 4'])})", f"*({t}*)p", f"* ( {t} * ) (a->b[2])", f"*({t} *)arg1[3]", f"*({t} *)a.b"])
    else:
        form = f"M2C_FIELD({rng.choice(['arg0', 'D_8000'])}, {t} *, {rng.choice(['0x10', '4'])})"
    return form


def stmt(rng):
    r = read(rng)
    op = rng.choice(["==", "!=", "<", ">", "<=", ">="])
    k = rng.random()
    if k < .35:
        return f"    if ({r} {op} 1) {{ x = 1; }}"
    if k < .6:
        return f"    if (3 {op} {r}) {{ x = 2; }}"
    if k < .75:
        return f"    if (({r}) {op} 2) x = 3;"
    if k < .9:
        return f"    x = {r};"
    return f"    while (y >= ({r})) y--;"


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    body = "\n".join(stmt(rng) for _ in range(rng.randint(1, 4)))
    src = f"void {name}(s32 arg0) {{\n    s32 x;\n{body}\n}}\n"
    asm = "\n".join(f"/* {i} */ " + rng.choice(OPS) if rng.random() < .8 else rng.choice(OPS) for i in range(rng.randint(0, 4)))
    return [src, name, asm]


FUNCTIONS = {"compare_load_sign.variants": args}
