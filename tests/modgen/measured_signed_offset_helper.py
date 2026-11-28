"""Generators for measured_signed_offset_helper (tests/module_diff.py): a `void f(s32 i, s32 j)` computing `(i * 0x68) + 0x18C` twice,
with a target listing holding the bias-first sequence (45-90 rows) and a candidate listing with `addiu $v0, $v0, 396`."""
NAME = "func_80001234"

TARGET = ["sll $a1, $s2, 1", "addu $a1, $a1, $s2", "sll $a1, $a1, 2", "addu $a1, $a1, $s2", "lui $v0, %hi({base})",
          "lw $v0, %lo({base})($v0)", "sll $a1, $a1, 3", "addiu $a1, $a1, 396", "jal {call}", "addu $a1, $v0, $a1"]


def variants(rng):
    base, call, idx = rng.choice(["D_80001000", "gBase"]), rng.choice(["foo", "func_80002000"]), rng.choice(["i", "idx"])
    t = [x.format(base=base, call=call) for x in TARGET]
    if rng.random() < .03:
        t[rng.randint(0, 9)] = "nop"
    cand = ["nop"] * rng.randint(0, 20) + [rng.choice(["addiu $v0, $v0, 396", "addiu $v0, $v0, 0x18c", "addiu $v0, $v0, 0x18C"] if rng.random() < .9 else ["nop"])] + ["nop"] * 3
    left = ["nop"] * rng.randint(36, 50) + t + ["nop"] * rng.randint(0, 20)
    n = max(len(left), len(cand))
    rows = [["i", left[i] if i < len(left) else "", cand[i] if i < len(cand) else ""] for i in range(n)]
    if rng.random() < .05:
        rows = rows[:rng.randint(0, 120)]
    sp = lambda: rng.choice(["", " "])
    off = f"({idx} * 0x68) + 0x18C"
    uses = rng.choice([[off, off]] * 8 + [[off], [off, off, off], [off, f"({idx} * 0x68) + 0x18c"], [off, f"({idx} * 0x67) + 0x18C"]])
    calls = "".join(f"    {(call if rng.random() < .93 else 'other')}({u});\n" for u in uses)
    mid = rng.choice([""] * 8 + [ f"    {idx} = 1;\n", f"    x = &{idx};\n", f"    {idx} += 2;\n", "    volatile int q;\n", f"    y = {idx} == 3;\n"])
    sig = rng.choice([f"void {NAME}(s32 {idx}, s32 j)"] * 6 + [f"void {NAME}(s32 {idx}, s32 j)\n", f"s32 {NAME}(s32 {idx}, s32 j)", f"void {NAME}(s32 {idx})"])
    ext = rng.choice([f"extern s32 {base};\n"] * 14 + ["", f"extern u32 {base};\n"])
    pre = rng.choice([""] * 10 + [ f"#define {idx} 3\n", f"#define {base} 4\n"])
    comment = rng.choice(["", "", "", "    /* c */\n"])
    src = ext + pre + sig + " {\n" + mid + calls + comment + "}\n"
    header = rng.choice([""] * 10 + [ "static inline int __repair_offset_helper(void);\n", f"#undef {idx}\n"])
    return [src, NAME, header, rows]


FUNCTIONS = {"measured_signed_offset_helper.variants": variants}
