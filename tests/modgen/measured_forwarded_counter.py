"""Generators for measured_forwarded_counter (tests/module_diff.py): a function with a `u16 next = current + 1;` before a guarded `if`, a
`callee` prototype tagged `/* extern */`, and target/prior rows (`beqz`/`addiu $a1, $a1, 1`, `jal callee`/`addiu $a1, $a1, -1`) with the
assembly listing the entry `$a0` reaching the call (or not)."""
from .wave3_m_common import NAME

DEFINE = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n"


def asm_for(rng, callee):
    lines = [rng.choice(["addiu $sp, $sp, -24", "addiu $sp,$sp,-0x18"]), "sw $ra, 20($sp)"]
    if rng.random() < .2:
        lines.append("lhu $v0, 2($a0)")
    if rng.random() < .15:
        lines.append(rng.choice(["move $a0, $s0", "lw $a0, 4($sp)", "addiu $a0, $a0, 1"]))
    if rng.random() < .25:
        lines += ["beqz $a2, .L1", "nop"]
    lines += [f"jal {callee}", "nop"]
    if rng.random() < .1:
        lines.append(f"jal {callee}")
    if rng.random() < .25:
        lines.append(".L1:")
    lines += ["lw $ra, 20($sp)", "jr $ra", "addiu $sp, $sp, 24"]
    return "\n".join(f"/* {4 * i:X} */ {l}" if rng.random() < .3 else l for i, l in enumerate(lines)) + "\n"


def args(rng):
    callee = rng.choice(["func_80001000", "bump"])
    nxt, cur = rng.choice([("nxt", "cur"), ("next", "n"), ("b", "a")])
    if rng.random() < .04:
        cur = nxt
    ty = rng.choice(["u16"] * 12 + ["s16", "u32"])
    cond = rng.choice(["flag != 0", "M2C_FIELD(obj, s32 *, 4) > 0", "x < 3", "g(x)", "x = 2", f"{nxt} == 1", "x"])
    inner = rng.choice([f"{callee}({nxt});", f"{callee}({nxt}, 1);", f"y = {nxt};", "y = 2;", f"{callee}(&{nxt});", f"{callee}({nxt}, 1, 2, 3);"])
    body = f"    {ty} {cur};\n    {ty} {nxt};\n    s32 flag;\n\n    {nxt} = {cur} + 1;\n    if ({cond}) {{\n        {inner}\n    }}\n"
    r = rng.random()
    if r < .05:
        body += f"    y = {nxt};\n"
    elif r < .08:
        body = "    volatile s32 v;\n" + body
    elif r < .1:
        body = body.replace("    if (", "    /* c */ if (", 1)
    proto = rng.choice([f"void {callee}(s32);  /* extern */\n"] * 9 + [f"void {callee}(void);  /* extern */\n", f"s32 {callee}(s32, s32);  /* extern */\n", ""])
    src = rng.choice(["", DEFINE]) + proto + f"void {NAME}(void) {{\n" + body + "}" + rng.choice(["", "\n"])
    left = ["lw $v0, 4($a0)", "beqz $v0, 12", "addiu $a1, $a1, 0x1", f"jal {callee}", "addiu $a1, $a1, -0x1", "jr $ra"]
    right = ["addiu $a0, $a0, -1", "nop", "sltiu $v0, $a0, 3"]
    if rng.random() < .1:
        left[2] = "addiu $a1, $a1, 2"
    if rng.random() < .08:
        left.insert(3, f"jal {callee}")
    if rng.random() < .08:
        right[0] = "addiu $a0, $a0, 1"
    n = max(len(left), len(right))
    rows = [[rng.choice([" ", "<", ">"]), left[i] if i < len(left) else "", right[i] if i < len(right) else ""] for i in range(n)]
    hdr = rng.choice([""] * 10 + ["typedef volatile s32 u16;", "typedef volatile u16 T;", "#define cur 1\n", "#define M2C_FIELD(a, b, c) 0\n"])
    return [src, NAME if rng.random() < .97 else "g", hdr, rows, asm_for(rng, callee)]


FUNCTIONS = {"measured_forwarded_counter.variants": args}
