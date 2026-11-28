"""Generators for direct_relocated_call_base (tests/module_diff.py): the test's copy-with-offset shape and random mutations."""


def variants(rng):
    sym = rng.choice(["assetBase", "gBase"])
    callee = rng.choice(["transfer", "copyData"])
    base, idx = rng.choice(["base", "p"]), rng.choice(["offset", "i"])
    slot = rng.choice([1, 1, 1, 2, 0])
    arg = f"$a{slot}"
    args = ["destination", "(s32)(%s + %s)" % (base, idx), "length"]
    if rng.random() < .06:
        args[1] = f"(s32)({base} - {idx})"
    if rng.random() < .06:
        args = args[:1]
    parts = ["x", "y", "z"]
    parts[slot % 3] = args[1] if len(args) > 1 else "x"
    call = f"{callee}({', '.join(parts)});" if rng.random() > .03 else f"{callee}(a);\n    {callee}(b);"
    decl = f"char *{base} = {sym};" if rng.random() > .06 else f"char *{base} = other;"
    extra = rng.choice([""] * 8 + [f"{base} += 8;", f"use({sym});", f"use({base});"])
    ity = rng.choice(["s32"] * 6 + ["float"])
    src = f"void copy(s32 destination, s32 length) {{\n    {decl}\n    {ity} {idx};\n    {idx} = length * 12;\n    {extra}\n    {call}\n}}\n"
    header = rng.choice([f"extern char {sym}[];"] * 8 + [f"extern char {sym}[4];", f"extern int {sym};", f"extern char {sym}[];\n#define {callee} cd",
                                                           f"extern char {sym}[];\n#define s32 int"])
    t = [("r", f"lui {arg}, %hi({sym})", f"lui $t0, %hi({sym})"), ("r", f"addiu {arg}, {arg}, %lo({sym})", f"addiu $t0, $t0, %lo({sym})")]
    for _ in range(rng.choice([0, 1, 2, 3, 9, 10])):
        t.append((" ", "sll $a2, $s0, 2", "sll $a2, $s0, 2"))
    t.append((" ", f"jal {callee}", f"jal {callee}"))
    off = rng.choice(["$v1", "$v0"])
    t.append(("r", f"addu {arg}, {off}, {arg}", f"addu {arg}, $t0, {off}"))
    r = rng.random()
    if r < .06:
        t = t[:-1]
    elif r < .1:
        t[-1] = ("r", t[-1][1], f"addu {arg}, $t1, {off}")
    elif r < .14:
        t[0] = (t[0][0], t[0][1], t[0][2].replace(sym, "zz"))
    elif r < .17:
        t[-1] = ("r", f"addu {arg}, $v0, $a3", t[-1][2])
    return [src, rng.choice(["copy"] * 20 + ["nope"]), header, t]


FUNCTIONS = {"direct_relocated_call_base.variants": variants}
