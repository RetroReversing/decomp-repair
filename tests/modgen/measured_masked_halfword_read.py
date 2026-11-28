"""Generators for measured_masked_halfword_read (tests/module_diff.py): a target listing with the masked word test and a candidate
listing with `andi ..., 65535`, padded to 20-80 rows, and an m2c draft `((M2C_FIELD(p, s32 *, 0x10) & m) == k) || ((u16) M2C_FIELD(p, s32 *, 16) != j)`."""
NAME = "func_80001234"


def variants(rng):
    off = rng.choice([8, 16, 0x24])
    base, word = rng.choice(["a1", "s0"]), rng.choice(["v0", "t0"])
    target = [f"lw ${word}, {off}(${base})", f"and $v1, ${word}, $a2", "beq $v1, $a2, .L1", f"addiu $a0, ${base}, 4", f"lhu $v0, {off}(${base})",
              "beq $v0, $zero, .L2", "nop"]
    if rng.random() < .05:
        target[4] = f"lhu $v0, {off + 4}(${base})"
    if rng.random() < .04:
        target[3] = f"addiu $a1, ${base}, 4"
    cand = ["lw $v0, 4($a0)", rng.choice(["andi $v0, $v0, 65535", "andi $v0, $v0, 65535", "andi $v0, $v1, 0xffff", "andi $v0, $v0, 255"]), "jr $ra"]
    rows = []
    for _ in range(rng.randint(8, 40)):
        rows.append(["i", "nop" if rng.random() < .5 else "addu $t0, $t1, $t2", "nop"])
    rows.insert(rng.randint(0, len(rows)), ["i", target[0], cand[0]])
    pos = rng.randint(0, len(rows))
    for t in target[1:]:
        rows.insert(min(len(rows), pos), ["i", t, ""])
        pos += 1
    for c in cand[1:]:
        rows.append(["i", "", c])
    rows = [[m, l, r] for m, l, r in rows]
    if rng.random() < .05:
        rows = rows[: rng.randint(0, 100)]
    # the target must be contiguous in the left column: rebuild that way most of the time
    if rng.random() < .95:
        left = ["nop"] * rng.randint(0, 20) + target + ["nop"] * rng.randint(0, 20)
        right = ["nop"] * rng.randint(0, 20) + cand + ["nop"] * rng.randint(0, 20)
        n = max(len(left), len(right))
        rows = [["i", left[i] if i < len(left) else "", right[i] if i < len(right) else ""] for i in range(n)]
    f = rng.choice(["p", "arg0"])
    o1, o2 = (hex(off), str(off)) if rng.random() < .95 else (hex(off), str(off + 4))
    if rng.random() < .03:
        o1 = "99999999999999999999999999999999999999999999"
    draft = rng.choice([
        f"if (((M2C_FIELD({f}, s32 *, {o1}) & 0xFF00) == 0x100) || ((u16) M2C_FIELD({f}, s32 *, {o2}) != 3)) {{ x = 1; }}\n",
        f"if (((M2C_FIELD({f}, s32 *, {o1}) & 0xFF00) == 0x100) || ((u16) M2C_FIELD({f}, s32 *, {o2}) != 3)) {{ x = 1; }}\n",
        f"if (((M2C_FIELD({f}, s32 *, {o1}) & 0xFF00) == 0x100) || ((u16) M2C_FIELD(q, s32 *, {o2}) != 3)) {{ x = 1; }}\n",
        f"y = (((M2C_FIELD({f}, s32 *, {o1}) & 1) == 0) || ((u16) M2C_FIELD({f}, s32 *, {o2}) != 3)) /* c */;\n",
        "x = 1;\n"])
    if rng.random() < .1:
        draft = draft + draft
    if rng.random() < .1:
        draft = "volatile int q;\n" + draft
    src = f"void {NAME}(s32 *{f}) {{\n    {draft}}}\n"
    return [src, NAME, "", rows]


FUNCTIONS = {"measured_masked_halfword_read.variants": variants}
