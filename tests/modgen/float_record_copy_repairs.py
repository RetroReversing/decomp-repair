"""Generators for float_record_copy_repairs: the test's three-float copy and call, with offsets, registers and the target's lw/sw varied."""


def asm_for(rng, d0, k):
    lines = []
    if rng.random() < .85:
        for o in (d0, d0 + 4, d0 + 8):
            if rng.random() < .93:
                lines.append(f"sw         $v0, 0x{o:X}($s0)" if rng.random() < .7 else f"sw $a0, {o}($s0)")
    if rng.random() < .85:
        for n, o in enumerate((0, 4, 8)):
            if rng.random() < .93:
                lines.append(f"lw         $a{k + n}, 0x{o:X}($v1)")
    for _ in range(rng.randint(0, 2)):
        lines.insert(rng.randint(0, len(lines)), rng.choice(["lwc1 $f0, 0x0($a2)", "nop", "swc1 $f2, 0x24($s0)", "lw $v0, 0x0($a2)", "sw $zero, 1($a0)"]))
    return "\n".join(lines) + ("\n" if rng.random() < .8 else "")


def args(rng):
    d0 = rng.choice([0x24, 0x24, 0x10, 0, 32])
    s0 = rng.choice([0, 0, 4, 0x20])
    dr = rng.choice(["0x%X", "%d"])
    fmt = lambda v: dr % v if rng.random() < .85 else str(v)
    cast = lambda: "(f32) " if rng.random() < .85 else ""
    n = rng.choice([1, 1, 1, 2])
    body = ""
    for _ in range(n):
        for j in range(3):
            dst = "arg0" if rng.random() < .96 else "arg1"
            off = d0 + 4 * j if rng.random() < .94 else d0 + 4 * j + 4
            body += f"    M2C_FIELD({dst}, f32 *, {fmt(off)}) = {cast()}M2C_FIELD(arg2, f32 *, {s0 + 4 * j if rng.random() < .96 else 0});\n"
    k = rng.choice([0, 1, 1, 1, 2])
    pre = ", ".join(["arg0 + 0x3C"] * k)
    pre = pre + ", " if pre else ""
    if rng.random() < .3:
        pre = "a, b, " if k >= 2 else pre
    q = rng.choice(["arg1"] * 8 + ["arg2"])
    base = rng.choice([0, 0, 0, 4])
    call = f"    g({pre}M2C_FIELD({q}, f32 *, {fmt(base)}), M2C_FIELD({q if rng.random() < .95 else 'arg0'}, f32 *, {fmt(base + 4)}), M2C_FIELD({q}, f32 *, {fmt(base + 8 if rng.random() < .95 else 0)}));\n"
    proto = rng.choice(["void g(void *, f32, f32, f32);\n", "void g(void *, f32, f32, f32);\n", "void g();\n", "void g(void);\n", "void g(f32, f32, f32);\n",
                        "extern void g(void *p, f32 a, f32 b, f32 c);\n", "", "void g(void *, void *, f32, f32, f32);\n"])
    if rng.random() < .15:
        proto += "typedef struct { f32 __repair_v[3]; } __repair_vec3;\n"
    if rng.random() < .1:
        call = call.replace("g(", "g (")
    src = proto + "\nvoid f(void *arg0, void *arg1, void *arg2) {\n" + (body if rng.random() < .9 else "") + (call if rng.random() < .9 else "") + "}\n"
    if rng.random() < .05:
        src = src.replace("0x", "0x0", 1)
    asm = asm_for(rng, d0, k)
    if rng.random() < .05:
        asm = None if rng.random() < .5 else ""
    return [src, "f" if rng.random() < .96 else "h", asm]


FUNCTIONS = {"float_record_copy_repairs.variants": args}
