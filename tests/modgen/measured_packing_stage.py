"""Generators for measured_packing_stage.variants (tests/module_diff.py): an accumulator multiply around a counter increment."""


def noise(rng):
    return rng.choice(["nop", "addiu $sp, $sp, -0x18", "sw $ra, 0x14($sp)", "lw $a0, 0x10($a1)", "jr $ra"])


def variants(rng):
    shift = rng.choice([1, 2, 4, 8, 8, 16, 30, 31, 3])
    reg = lambda: rng.choice(["$v0", "$v1", "$t0", "$t1", "$a0", "$s0"])
    byte, acc, counter, tmp = reg(), reg(), reg(), reg()
    t_acc = acc
    seq_t = ["lbu %s, 0x0($a1)" % byte, "sll %s, %s, %d" % (acc, acc, shift), "addiu %s, %s, 1" % (counter, counter), "or %s, %s, %s" % (acc, acc, byte)]
    c_acc = acc if rng.random() < .95 else reg()
    cshift = shift if rng.random() < .95 else shift + 1
    seq_c = ["lbu %s, 0x0($a1)" % byte, "addiu %s, %s, 1" % (counter, counter), "sll %s, %s, %d" % (tmp, c_acc, cshift), "or %s, %s, %s" % (c_acc, tmp, byte)]
    rows = [(" ", noise(rng), noise(rng)) for _ in range(rng.randint(0, 3))]
    left = list(seq_t)
    right = list(seq_c)
    for i in range(4):
        rows.append((rng.choice([" ", "r", "r"]), left[i] if rng.random() < .96 else "", right[i] if rng.random() < .96 else ""))
    rows += [(" ", noise(rng), noise(rng)) for _ in range(rng.randint(0, 3))]
    if rng.random() < .1:
        rows = [("r", a, "") for _, a, _ in rows]
    factor = rng.choice([str(1 << shift), hex(1 << shift), "0X%X" % (1 << shift), str((1 << shift) + 1), "0" + str(1 << shift)]) if rng.random() < .95 else "256"
    names = ["var_a", "var_b", "var_c"]
    types = [rng.choice(["s32", "s32", "u32"]), rng.choice(["s32", "s32", "s16"]), rng.choice(["u8", "u8", "s8"])]
    if rng.random() < .1:
        names = ["x", "x", "x"]
    cmt = rng.choice(["", "", "/* c */ ", "// c\n        "]) if rng.random() < .2 else ""
    stmt = "%s%s += 1;\n        %s = (%s * %s) | %s;" % (cmt, names[0], names[1], names[1], factor, names[2])
    decls = "".join("    %s %s;\n" % (t, n) for t, n in zip(types, names[:3]) if True)
    src = "void func(u8 *arg0)\n{\n%s    while (1) {\n        %s\n    }\n}\n" % (decls, stmt)
    if rng.random() < .05:
        src = src.replace("while", "volatile int v;\n    while")
    hdr = rng.choice(["", "", "#define var_a 1\n"])
    return [src, "func" if rng.random() < .97 else "nope", hdr, [list(r) for r in rows]]


FUNCTIONS = {"measured_packing_stage.variants": variants}
