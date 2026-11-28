"""Generators for measured_wide_division_stride (tests/module_diff.py): KMC rows with the byte-stride load and the m2c draft
`ptr = M2C_FIELD(&g, s32 **, K) + (*M2C_FIELD(&g, s32 **, K) * 8); return (u32) __udivdi3(...)`."""
from .wave5_l_common import wrap

NAME = "func_80001234"
NOISE = ["nop", "addiu $sp, $sp, -24", "move $a0, $s0", "jr $ra", "lw $t0, 4($sp)"]


def variants(rng):
    high = rng.choice([8, 16, 0x18, 0x20, 12 if rng.random() < .1 else 40])
    low = high + (4 if rng.random() < .93 else 8)
    div = rng.choice([10, 100, 0x3c, 1000])
    sh_t = "3" if rng.random() < .95 else "2"
    sh_c = "5" if rng.random() < .95 else "4"
    fmt = lambda v: rng.choice([str(v), str(v), hex(v)])
    target = ["lw $v0, ($v1)", f"sll $v0, $v0, {sh_t}", "addu $v1, $v1, $v0", f"lw $a0, {fmt(high)}($v1)", f"lw $a1, {fmt(low)}($v1)",
              "jal __udivdi3", f"addiu $a3, $zero, {fmt(div)}"]
    ch, cl = (high, low) if rng.random() < .93 else (high + 8, low + 8)
    cand = ["lw $v0, ($v1)", f"sll $v0, $v0, {sh_c}", "addu $v1, $v1, $v0", f"lw $a0, {ch}($v1)", f"lw $a1, {cl}($v1)", "jal __udivdi3", "nop"]
    pre = [rng.choice(NOISE) for _ in range(rng.randint(0, 3))]
    rows = [[" ", x, x] for x in pre]
    for k in range(len(target)):
        rows.append(["|", rng.choice(["", " ", "  "]) + target[k].replace(", ", rng.choice([", ", ",  "])), cand[k]])
    if rng.random() < .1:
        rows[len(pre) + 2][1] = ""
    g, v = rng.choice([("D_80001000", "var_v1"), ("gTable", "ptr")])
    base = f"M2C_FIELD(&{g}, s32 **, {rng.choice(['0x10', '16', '4'])})"
    sp = lambda: rng.choice(["", " ", "\n    "])
    d = rng.choice([high, high] + [high + 8]) if rng.random() < .1 else high
    call = (f"{v} = {base} + (*{base} * 8);{sp()}return (u32) __udivdi3(M2C_FIELD({v}, s32 *, {fmt(d)}), M2C_FIELD({v}, s32 *, {fmt(low)}), 0, {fmt(div)});")
    if rng.random() < .05:
        call = call.replace("0, ", "0 , 1, ", 1)
    decl = rng.choice([f"    void *{v};\n"] * 8 + [f"    s32 *{v};\n"])
    ext = rng.choice(["u64 __udivdi3(s32, s32, M2C_UNK, M2C_UNK);\n"] * 8 + ["u64 __udivdi3(s32, s32);\n", ""])
    src = wrap(rng, NAME, decl + "    " + call, ext, "u32", "void *arg0")
    header = rng.choice([""] * 8 + ["u64 __udivdi3();", "typedef int __repair_u64_word_aligned;"])
    return [src, NAME, header, rows]


FUNCTIONS = {"measured_wide_division_stride.variants": variants}
