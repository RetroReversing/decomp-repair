"""Generators for load_store_order_repairs (tests/module_diff.py): a global store before a load through a pointer, and
the component-before-resets assembly/source pair."""


def variants(rng):
    stored = rng.choice(["D_800E1A68", "D_800E1A68", "tmp", "gA"])
    val = rng.choice(["0", "1", "arg1", "foo(1)", "M2C_FIELD(arg0, u8 *, 4)", "x + 1"])
    lhs = rng.choice(["D_800C7E6C", "D_800C7E6C", "gA", "tmp"])
    rhs = rng.choice(["M2C_FIELD(arg0, u8 *, 0x44)", "arg0->x", "*(s32 *) arg0", "arg0[1]", "arg1", "bar(M2C_FIELD(arg0, s32 *, 4))",
                      f"M2C_FIELD(arg0, u8 *, 0x44) + {stored}"])
    ind2 = rng.choice(["    "] * 9 + ["  "])
    lines = [f"    {stored} = {val};", f"{ind2}{lhs} = {rhs};"]
    if rng.random() < .3:
        lines.insert(0, f"    D_1 = 2;")
        lines.append("    D_9 = M2C_FIELD(arg0, u8 *, 8);")
    decl = rng.choice(["", "    s32 tmp;\n", "    u8 *tmp[2];\n", "    int gA;\n"])
    src = "void f(void *arg0, s32 arg1) {\n" + decl + "\n".join(lines) + "\n}\n"
    return [src, rng.choice(["f"] * 14 + ["zz"])]


def component(rng):
    first, second = rng.choice([("D_a", "D_b")] * 8 + [("D_a", "D_a"), ("D_a", "D_c")])
    asm = [f"/* 1 */ lwc1 $f0, 0x8($a0)", f"lui $at, %hi({first})", f"sw $zero, %lo({first})($at)", f"lui $a2, %hi({second})",
           f"sw $zero, %lo({second})($a2)", "beqz $a1, .L80001000", "swc1 $f0, 0x1c($sp)"]
    if rng.random() < .2:
        asm.insert(rng.randint(1, 5), "nop")
    if rng.random() < .15:
        asm[-1] = "sw $f0, 0x1c($sp)"
    asm_t = rng.choice(["\n", "\r\n"]).join(asm)
    vec = rng.choice(["v"] * 9 + ["w"])
    reset_second = rng.choice([second] * 8 + ["D_zz"])
    src = ("void f(void *arg0, s32 arg1) {\n    Vec3 v;\n    s32 k;\n" + "    k = 1;\n"
           + f"    {first} = NULL;\n    {reset_second} = {rng.choice(['0', 'NULL'] * 4 + ['1'])};\n"
           + f"    {vec}.xyz[2] = M2C_FIELD({rng.choice(['arg0'] * 6 + [first])}, f32 *, {rng.choice(['8', '0x8', '4'])});\n}}\n")
    header = (f"extern void *{first};\nextern void *{second};\n" + rng.choice(["typedef struct { f32 xyz[3]; } Vec3;\n"] * 8 + ["typedef struct { f32 q[3]; } Vec3;\n", ""]))
    if rng.random() < .1:
        header = header.replace("extern void *" + second, "extern int " + second)
    return [src, rng.choice(["f"] * 14 + ["zz"]), asm_t, header]


FUNCTIONS = {"load_store_order_repairs.variants": variants, "load_store_order_repairs.component_before_resets": component}
