"""Generators for measured_lookup_owner.variants: a guarded two-level lookup in m2c C and the measured rows around it."""
NUMS = ["0x10", "0x14", "8", "0x4", "12", "0x1C"]


def numspell(rng, n):
    return rng.choice([n, n, "0x%X" % int(n, 0) if rng.random() < .0 else n])


def rows(rng, outer, inner, callee, good):
    target = ["move $s0, $a0", f"lw $v0, {outer}($s0)", f"lw $v0, {inner}($v0)", "beqz $v0, .L1", "nop", f"jal {callee}", "move $a1, $v0", "nop"]
    cand = ["move $s0, $a0", f"lw $v0, {outer}($s0)", f"lw $a0, {inner}($v0)", "beqz $a0, .L1", "nop", f"jal {callee}", "nop"]
    if not good:
        r = rng.random()
        if r < .25:
            cand[2] = f"lw $a0, {rng.choice(NUMS)}($v0)"
        elif r < .45:
            target[5] = "jal other"
        elif r < .6:
            target[0] = "move $s1, $a0"
        elif r < .75:
            cand[0] = "nop"
        elif r < .9:
            target[6] = "nop"
        else:
            cand.pop(3)
    n = max(len(target), len(cand))
    out = []
    for k in range(n):
        t = target[k] if k < len(target) else ""
        c = cand[k] if k < len(cand) else ""
        if rng.random() < .3:
            t = "  " + t.replace(", ", ",  ")
        out.append([rng.choice(["i", ""]), t, c])
    return out


def source(rng, outer, inner, callee):
    first, second, owner = rng.choice([("temp_v0", "temp_v1", "arg0"), ("a", "b", "obj"), ("x", "x", "arg0"), ("x", "y", "x")])
    proto = rng.choice([f"void *{callee}(s32);"] * 20 + [f"void *{callee}(s32, s32);", f"s32 {callee}(s32);"])
    sig = rng.choice([f"void f(void *{owner})"] * 20 + [f"void f(s32 {owner})"])
    d1 = rng.choice([f"s32 {first};"] * 20 + [f"u32 {first};"])
    d2 = rng.choice([f"void *{second};"] * 20 + [f"s32 {second};"])
    mo, mi = outer, inner
    if rng.random() < .08:
        mo = rng.choice(NUMS)
    ref = rng.choice([f"{second}"] * 20)
    body = (f"\n    {d1}\n    {d2}\n\n    {first} = M2C_FIELD(M2C_FIELD({owner}, void **, {mo}), s32 *, {mi});\n"
            f"    if ({first} != 0) {{\n        {second} = {callee}({first});\n        if ({second} != NULL) {{\n"
            f"            M2C_FIELD({ref}, s32 *, 4) = 0;\n        }}\n    }}\n")
    if rng.random() < .05:
        body = body.replace("0;\n", "0; // c\n", 1)
    if rng.random() < .05:
        body += f"    {first} = 1;\n"
    if rng.random() < .05:
        body = body.replace("NULL", "0")
    head = f"{proto}\n{sig} {{{body}}}\n"
    if rng.random() < .03:
        head = "#define " + rng.choice([first, owner]) + " 1\n" + head
    return head


def variants(rng):
    outer, inner = rng.choice(NUMS), rng.choice(NUMS)
    if rng.random() < .03:
        outer = "010"
    callee = rng.choice(["func_80001000", "lookup", "get_obj"])
    src = source(rng, outer, inner, callee)
    header = rng.choice([""] * 12 + [f"void *{callee}(void);", "#define Q 1"])
    return [src, "f", header, rows(rng, outer, inner, callee, rng.random() < .85)]


FUNCTIONS = {"measured_lookup_owner.variants": variants}
