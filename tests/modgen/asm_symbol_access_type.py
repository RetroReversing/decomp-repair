"""Generators for asm_symbol_access_type: m2c word accesses of a table symbol where the target loads/stores another width."""

OPS = ["lwc1", "swc1", "lw", "sw", "lh", "lhu", "sh", "lb", "lbu", "sb"]


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    syms = rng.sample(["D_8011F328", "D_8011F2FD", "D_802038EC", "tbl", "D_80100000"], rng.randint(1, 3))
    lines, decls, asm = [], [], []
    for sym in syms:
        kind = rng.choice(["scalar", "scalar", "bytearr"])
        if kind == "bytearr":
            decls.append(rng.choice([f"extern char {sym}[];", f"extern u8 {sym}[];", f"extern unsigned  char {sym}[];", f"extern volatile s8 {sym}[];", f"extern s32 {sym}[];"]))
            lines.append(rng.choice([f"{sym}[offset] = 0;", f"y = {sym}[o + 1];", f"&{sym}[o];", f"{sym}[o]++;", f"z = {sym}[1][2];", f"q = {sym} [ o ];"]))
        else:
            ty = rng.choice(["s32", "u32", "f32", "u16", "s8", "int", "M2C_UNK", "M2C_UNK16", "unsigned  short", "float"])
            addr = rng.choice([f"(u8 *)&{sym} + o", f"{sym} + o", f"(u8 *)&{sym} + 0x4", f"{sym}", f"(u8 *)&{sym} + *(s32 *)(o + 4)", f"(u8 *)&{sym} + {syms[0]} * 2"])
            cast = rng.choice([f"*({ty} *)({addr})", f"*(({ty} *)({addr}))", f"*({ty} *) ({addr})", f"*({ty} *){sym}"])
            lines.append(rng.choice([f"{cast} = scale * size;", f"v = {cast};", f"{cast} += 1;"]))
        for _ in range(rng.randint(0, 2)):
            asm.append(f"/* 1 */ {rng.choice(OPS) if rng.random() < .4 else rng.choice(OPS[:6] + ['lb', 'sb'])} $v0, %lo({sym})($at)")
    if rng.random() < .1:
        asm.append("/* x */ lw $v0, 4($sp)")
    src = "\n".join(decls) + f"\nvoid {name}(int o, int offset) {{\n    " + "\n    ".join(lines) + "\n}\n"
    return [src, name if rng.random() < .95 else "g", "\n".join(asm) if rng.random() < .95 else ""]


FUNCTIONS = {"asm_symbol_access_type.variants": args}
