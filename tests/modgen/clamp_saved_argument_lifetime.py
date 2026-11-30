"""Generators for clamp_saved_argument_lifetime (tests/module_diff.py): a sampled scale, clamp and call in C, with aligned
target/candidate rows holding the witnessed saved-float pattern (mul.s into a saved register, a bc1tl reload, mfc1 $a3 then jal) and
the donor `jal sample(a1, a2)` + `mov.s`; each piece is broken now and then so both answers occur."""

from decomprepair.clamp_saved_argument_lifetime import variants

SAVED = ["$f20", "$f22", "$f24", "$f20", "$f20"]


def args(rng):
    p = rng.random
    reg = rng.choice(SAVED)
    other = rng.choice(["$f4", "$f6", "$f8", "$f12"])
    off = rng.choice([0x10, 0x10, 0x14, 0x20])
    base = rng.choice(["$s0", "$s1", "$v0"])
    bound = rng.choice(["1.5f", "2.0f", "0.75f"])
    scale = rng.choice(["0.5f", "0.25f"])
    sample, call = rng.choice([("func_80001000", "func_80002000"), ("sampler", "put"), ("func_80001010", "func_80002010")])
    rend_sample = "func_80001000+0x10" if sample == "func_80001010" and p() < .7 else sample
    rend_call = "func_80002000+0x10" if call == "func_80002010" and p() < .7 else call
    donor_name = rng.choice([sample, sample, "other"])
    donor_rend = "func_80001000+0x10" if donor_name == "func_80001010" else donor_name
    second, third = rng.choice([(2, 3), (0, 1), (4, 8)])
    a1 = "move $a1, $zero" if second == 0 else f"addiu $a1, $zero, {second}"
    a2 = f"addiu $a2, $zero, {third}"

    t = []

    def row(left, right=None, marker=" "):
        t.append((marker, left, left if right is None else right))

    # donor chain
    row("nop")
    row(a1)
    row(f"jal {donor_rend}")
    row(a2)
    row(f"mov.s {reg}, $f0")
    if p() < .1:
        t[-1] = (" ", f"mov.s {reg}, $f0", "mov.s $f4, $f0")
    row("nop")
    # witness
    row(f"jal {rend_sample}")
    for _ in range(rng.randint(5, 5) if p() < .93 else 4):
        row(rng.choice(["nop", "addu $a0, $s0, $zero", "lw $a0, 0x4($sp)"]))
    row(f"mul.s {reg}, $f0, $f2", f"mul.s {other}, $f0, $f2" if p() < .93 else f"mul.s {reg}, $f0, $f2")
    row(f"lwc1 {other}, 0x{off:x}({base})")
    for _ in range(rng.randint(0, 4)):
        row(rng.choice(["nop", "c.lt.s $f0, $f2", "addiu $t0, $t0, 1"]))
    for _ in range(2):
        row("nop")
    row("bc1tl $L1" if p() < .95 else "beqz $t0, $L1")
    row(f"swc1 {other}, 0x{off:x}({base})" if p() < .95 else "nop")
    row(f"lwc1 {reg}, 0x{off:x}({base})", f"lwc1 {other}, 0x{off:x}({base})" if p() < .93 else f"lwc1 {reg}, 0x{off:x}({base})")
    row(f"mfc1 $a3, {reg}", f"mfc1 $a3, {other}")
    row("nop")
    row(f"jal {rend_call}")
    row("nop")
    rows = []
    for m, l, r in t:
        if p() < .05:
            rows.append([m, "", r])
        else:
            rows.append([m, l, r])
    for _ in range(rng.randint(0, 3)):
        rows.append([" ", "nop", "nop"])

    v = "result"
    old = "old"
    fld = f"*((f32*)(((char*)p)+0x{off:x}))"
    carry = "carry"
    decls = "".join(f"    f32 {n};\n" for n in (carry, v, old) if p() < .96)
    pre = f"    {carry} = {sample if rng.random() < .85 else 'other'}(arg, {second}, {third});\n" if p() < .95 else ""
    gap = "    foo();\n" if p() < .3 else ""
    body = (f"{pre}{gap}    {v} = {sample}(arg, 1, 2) * {scale};\n    {old} = {fld};\n    {v} = (({v} - {old}) * {scale}) + {old};\n"
            f"    {fld} = {v};\n    if ({v} < (-{bound})) {{ {fld} = -{bound}; }} else if ({v} > {bound}) {{ {fld} = {bound}; }}\n"
            f"    {v} = {fld};\n    {call}(p, 1, 2, {v if p() < .93 else 'arg'}, 3, 4);\n")
    if p() < .3:
        body += f"    bar({v if p() < .2 else carry});\n"
    src = f"void f(char *p, f32 arg) {{\n{decls}{body}}}\n"
    header = f"void {call}(void *a, int b, int c, f32 d, int e, int g);\n" if p() < .93 else ""
    return [src, "f", rows, header]


FUNCTIONS = {"clamp_saved_argument_lifetime.variants": args}
WRAPPERS = {"clamp_saved_argument_lifetime.variants": lambda s, n, r, h: variants(s, n, r, header=h)}
