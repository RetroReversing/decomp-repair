"""Generators for measured_pointer_displacement: `dst = (base + offset) - N;` drafts and addu/addiu row pairs."""
NAMES = ["func_80001234", "step"]
PERTURB = ["amount", "same", "decl", "offset", "macro", "nostmt", "esc", "hex", "short", "tagdiff", "outsame"]


def source(rng, name, p):
    dst, base, off = "dst", "base", "off"
    if p == "same":
        off = "base"
    amount = {"amount": "8", "hex": "0x10"}.get(p, "16")
    decl = {"decl": "s32 *"}.get(p, "void *")
    odecl = "u32" if p == "offset" else "s32"
    macro = "#define dst 1\n" if p == "macro" else ""
    pre = "if (c) " if p == "nostmt" else ""
    esc = "    use(&dst);\n" if p == "esc" else ""
    return (f"{macro}void {name}(s32 c) {{\n    {decl}dst;\n    void *base;\n    {odecl} off;\n{esc}    {pre}{dst} = ({base} + {off}) - {amount};\n}}\n")


def rows(rng, p):
    amount = 8 if p == "amount" else 16
    tamount = 16 if p == "amount" else amount
    if p == "hex":
        tamount = 16
    t1 = "addu $a2, $a0, $a1"
    t2 = f"addiu $a2, $a2, -{tamount}"
    if p == "outsame":
        t2 = f"addiu $a3, $a2, -{tamount}"
    c1 = "addu $a2, $a0, $a1" if p != "tagdiff" else "addu $a3, $a0, $a1"
    c2 = f"addiu $a3, $a2, -{tamount}"
    left = ["nop", t1, t2, "jr $ra"]
    right = ["nop", c1, c2, "jr $ra"]
    if p == "short":
        left, right = left[:2], right[:2]
    return [(rng.choice(["r", " "]), l, r) for l, r in zip(left, right)]


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB + [None] * 12)
    return [source(rng, name, p), name if rng.random() < .97 else "zz", "", rows(rng, p)]


FUNCTIONS = {"measured_pointer_displacement.variants": args}
