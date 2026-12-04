"""Generators for range_case_switch_repairs (tests/module_diff.py): the four m2c shapes (range test with an empty arm, joined range, bounded
guard, discrete mode) with random constants, bodies and assembly."""


def body(rng):
    return rng.choice(["a();", "a(); b();", "x = 1;\n        y = 2;", "if (c) break;", "case 3: a();", "/* c */ a();", "", "#if X\n a();\n#endif", "while (c) { break; }", "volatile_read();"])


def shape(rng, indent):
    x = rng.choice(["x", "sel"])
    k = rng.choice([4, 4, 1, 8, 9, 0, 3])
    kk = k if rng.random() < .9 else k + 1
    suffix = rng.choice(["U", "u", ""])
    return (f"{indent}if ({x} >= {k}U) {{\n{indent}    if ({x} != {kk}{suffix}) {{\n{indent}    }} else {{{body(rng)}}}\n{indent}}} else {{{body(rng)}}}\n")


def joined(rng, indent):
    x = rng.choice(["selected", "x"])
    lo = rng.choice([2, 2, 3, 5, 0])
    hi = lo + rng.choice([2, 2, 1, 3, 5, 0])
    lower = lo - 1 if rng.random() < .93 else lo
    jump = rng.choice(["{ goto run; }", "{ goto run; }", "{ if (check()) { goto run; } else { goto run; } }", "{ goto other; }", "{ if (check()) { goto run; } else { goto run2; } }"])
    jump = jump.replace("{ if", "if").replace("} }", "}") if "check" in jump else jump
    upper_x = x if rng.random() < .95 else "z"
    upper_v = hi if rng.random() < .95 else hi + 1
    label = rng.choice(["run:", "run:", "other:", "run :"])
    first = f"if ({x} != {lower}) {{ }} else " + (jump if jump.startswith("{") else "{ " + jump + " }")
    return (f"{indent}if ({x} < {hi}) {{\n{indent}    if ({x} < {lo}) {{\n{indent}        {first}\n{indent}    }} else {{\n{indent}        {body(rng)}\n"
            f"{indent}    }}\n{indent}}} else if ({upper_x} == {upper_v}) {{\n{indent}{label}\n{indent}    {body(rng)}\n{indent}}}\n")


def bounded(rng, indent):
    x = rng.choice(["mode", "x"])
    lo, hi = rng.choice([(1, 3), (2, 4), (1, 8), (3, 3), (1, 2), (5, 9), (0, 3)])
    return f"{indent}if ((({x} >= 0) && ({x} >= {lo})) && ({x} < {hi})) {{\n{indent}    {body(rng)}\n{indent}}}\n" + rng.choice(["", "", f"{indent}else {{ z(); }}\n"])


def discrete(rng, indent, offset, value):
    sel = rng.choice(["mode", "m"])
    load = rng.choice([f"*(s16 *)((char *)p + {offset})", f"*(u16*)((char*)p+{offset})", f"(*(s16 *)((char *)p + {offset}))", f"*(s32 *)((char *)p + {offset})"])
    return f"{indent}{sel} = {load};\n{indent}if (({sel} == 0) || ({sel} == {value})) {{\n{indent}    {body(rng)}\n{indent}}}\n"


def args(rng):
    name = rng.choice(["f"] * 14 + ["A::f"])
    offset = rng.choice([0x2a, 0x10, "0x2A", 42, 0x2a, 0x10, 0x2a, "0x2A"] + ["052"] * (rng.random() < .05))
    value = rng.choice([3, 5, 1, 0])
    reg = rng.choice(["$v0", "$t0"])
    insns = [f"lhu {reg}, {offset}($a0)", f"beqz {reg}, .L1", f"addiu $v1, $zero, {value}", f"bne {reg}, $v1, .L2"] if rng.random() < .8 else \
        [f"lh {reg}, 0x10($a0)", f"beqz {reg}, .L1", f"addiu $v1, $zero, {value}", f"bne {reg}, $v1, .L2"]
    if rng.random() < .1:
        insns[3] = f"bne {reg}, $v1, 4"
    asm = "\n".join(f"/* {i:X} 80000000 00000000 */ {s}" for i, s in enumerate(insns))
    if rng.random() < .2:
        asm = ""
    if rng.random() < .1:
        asm = asm.replace("0x2a", "010")
    parts = []
    for _ in range(rng.randint(1, 3)):
        kind = rng.choice(["shape", "joined", "bounded", "discrete", "shape", "joined"])
        indent = rng.choice(["    ", "  ", ""])
        if kind == "shape":
            parts.append(shape(rng, indent))
        elif kind == "joined":
            parts.append(joined(rng, indent))
        elif kind == "bounded":
            parts.append(bounded(rng, indent))
        else:
            parts.append(discrete(rng, indent, offset if rng.random() < .85 else 0x44, value))
    decls = "".join(f"    {rng.choice(['int', 'volatile int', 's32'])} {v};\n" for v in ["selected", "x", "mode", "sel", "m"] if rng.random() < .7)
    src = f"void {name}(int state, char *p) {{\n{decls}" + "".join(parts) + "}\n"
    return [src, name if rng.random() < .96 else "g", asm]


FUNCTIONS = {"range_case_switch_repairs.variants": args}
