"""Generators for measured_kmc_command (tests/module_diff.py): 40..90 rows with the allocator/command-word sequence and the m2c draft."""
from .wave5_l_common import wrap

NAME = "func_80001234"
NOISE = ["nop", "addiu $sp, $sp, -32", "sw $ra, 20($sp)", "move $a0, $s0", "lw $t0, 4($sp)", "jr $ra"]


def variants(rng):
    alloc, init = rng.choice([("func_80002000", "func_80002100"), ("alloc", "setup")])
    field = rng.choice([8, 12, 0x10])
    hi, lo = rng.choice([(0x1234, 0x5678), (0x10, 0x20), (0x8000, 0x1)])
    word = (hi << 16) | lo
    hx = lambda v: rng.choice([str(v), hex(v)])
    target = [f"jal {alloc}", "move $s1, $v0", "move $s2, $v0", f"jal {init}", "move $a0, $s2", f"lw $v1, {field}($s1)", f"lui $a0, {hx(hi)}",
              f"ori $a0, $a0, {hx(lo)}", "addiu $v0, $v1, 8", f"sw $v0, {field}($s1)", "sw $a0, ($v1)", f"jal {alloc}", "sw $s2, 4($v1)"]
    if rng.random() < .1:
        target[5] = f"lw $v1, {field + 4}($s1)"
    rows = [[" ", rng.choice(NOISE), ""] for _ in range(rng.randint(0, 3))]
    for _ in range(len(rows)):
        rows[_][2] = rows[_][1]
    for k in range(rng.randint(14, 40)):
        n = rng.choice(NOISE)
        rows.insert(rng.randint(0, 3), [" ", n, n])
    at = len(rows)
    if rng.random() < .9:
        pos = rng.randint(0, len(rows))
        rows = rows[:pos] + [[" ", x, x] for x in target[:10]] + [["|", "sw $a0, ($v1)", "sw $a1, ($v1)"]] + [[" ", x, x] for x in target[11:]] + rows[pos:]
        rows.insert(pos + 5, ["|", "", f"lui $a1, {hi}"])
        rows.insert(pos + 6, ["|", "", f"ori $a1, $a1, {lo}" if rng.random() < .95 else "nop"])
    else:
        rows += [[" ", x, x] for x in target]
    if rng.random() < .05:
        rows = rows[:30]
    ctx, val, cur = rng.choice([("ctx", "val", "cur"), ("temp_v0", "var_s1", "temp_v1")])
    sp = lambda: rng.choice(["", " ", "\n    "])
    w = rng.choice([str(word), hex(word)]) if rng.random() > .1 else str(word + 1)
    f2 = rng.choice([str(field), hex(field)])
    draft = (f"{ctx} = getctx();{sp()}{val} = {alloc}();{sp()}{init}({val});{sp()}{cur} = M2C_FIELD({ctx}, void **, {f2});{sp()}"
             f"M2C_FIELD({ctx}, void **, {f2}) = (void *) ({cur} + 8);{sp()}M2C_FIELD({cur}, s32 *, 0) = {w};{sp()}"
             f"M2C_FIELD({cur}, s32 *, 4) = {val};{sp()}{val} = {alloc}({w});")
    decl = f"    s32 {val};\n" if rng.random() > .1 else ""
    pre = f"s32 {alloc}();\n" if rng.random() > .1 else ""
    src = wrap(rng, NAME, decl + "    " + draft, pre, "void", "void")
    header = rng.choice([""] * 9 + ["int __repair_command_word;"])
    return [src, NAME, header, rows]


FUNCTIONS = {"measured_kmc_command.variants": variants}
