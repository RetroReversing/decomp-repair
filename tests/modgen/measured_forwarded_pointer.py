"""Generators for measured_forwarded_pointer (tests/module_diff.py): `void f(void *p, s32 n)` calling a prototyped all-`s32` callee with `n & mask` first,
and the target's setup assembly (two `lhu` through `$a0`, an `andi` into `$a1`, stack argument stores)."""
from .wave3_m_common import NAME


def asm_args(rng, nargs, mask):
    lines = []
    if rng.random() < .8:
        lines.append(rng.choice(["addiu $sp, $sp, -0x28", "addiu $sp,$sp,-24"]))
    lines += [f"lhu $a2, {rng.choice(['4', '0x4'])}($a0)", f"lhu $a3, 6($a0)"]
    if rng.random() < .9:
        lines.append(f"andi $a1, $a1, {rng.choice([mask, '0xFFFF', hex(int(mask, 0))])}")
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(["lui $t0, 0x8000", "move $t1, $t2", "sll $t3, $t3, 2", "ori $t4, $t4, 1", "nop", "addu $t5, $t6, $t7", "lw $t0, 8($s0)", "lhu $v0, 2($a0)"]))
    for i in range(max(0, nargs - 3)):
        lines.append(f"sw $t{i}, {rng.choice([hex(16 + 4 * i), str(16 + 4 * i)])}($sp)")
    if rng.random() < .1:
        lines.pop(rng.randrange(len(lines)))
    if rng.random() < .05:
        lines.append("sw $ra, 0x14($sp)")
    if rng.random() < .05:
        lines.append("move $a0, $s0")
    lines += [rng.choice(["jal callee", "jal callee + 4", "jal callee"]), rng.choice(["nop", "nop", "move $t0, $t1", "jr $ra", "lw $a0, 0($sp)"])]
    if rng.random() < .05:
        lines.insert(rng.randint(0, len(lines)), "jal other")
    return "\n".join(f"/* {4 * i:X} */ {l}" if rng.random() < .3 else l for i, l in enumerate(lines)) + "\n"


def variants(rng):
    nargs = rng.choice([4, 5, 5, 6])
    mask = rng.choice(["0xFF", "255", "0xFFF"])
    ptr, arg = "p", rng.choice(["n"] * 12 + ["p"])
    args = [f"{arg} & {mask if rng.random() < .9 else '0xFF'}"] + [rng.choice(["a", "b", "1", "x + 1", "f(2, 3)", "(s32)c"]) for _ in range(nargs - 1)]
    params = ", ".join(["s32"] * nargs) if rng.random() < .9 else ", ".join(["s32"] * (nargs - 1) + ["u32"])
    if rng.random() < .1:
        params = params.rsplit(",", 1)[0]
    decl = f"void callee({params});\n"
    sig = f"void {NAME}(void *{ptr}, s32 {arg})" if arg != "p" else f"void {NAME}(void *p, s32 p)"
    stmt = f"    callee({', '.join(args)});"
    if rng.random() < .1:
        stmt = rng.choice(["    if (a) {\n    ", "    p = 0;\n", "    p++;\n", "    s32 *p;\n", "    x = &p;\n", "    y = p;\n"]) + stmt.lstrip(" ") if False else rng.choice(["    if (a) ", "    p = 0;\n    ", "    p++;\n    ", "    s32 *p;\n    ", "    x = &p;\n    ", "    y = p;\n    ", "    callee(1, 2, 3, 4);\n    "]) + stmt.lstrip()
    src = decl + sig + " {\n" + stmt + "\n}\n"
    if rng.random() < .05:
        src += decl
    header = rng.choice([""] * 8 + ["#define callee other", "#define s32 int"])
    asm = asm_args(rng, nargs, mask)
    return [src, NAME if rng.random() < .97 else "g", header, asm]


FUNCTIONS = {"measured_forwarded_pointer.variants": variants}
