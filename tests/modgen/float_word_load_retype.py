"""Generators for float_word_load_retype (tests/module_diff.py): word reads into float locals and word operands of `*` and `/`."""


def args(rng):
    kind = rng.choice(["f32"] * 6 + ["float", "register f32", "s32", "u32"])
    word = rng.choice(["s32", "u32", "int", "unsigned int", "unsigned", "M2C_UNK32", "s16"])
    lines = []
    for _ in range(rng.randint(1, 4)):
        addr = rng.choice(["src + i * 4", "(src + i * 4)", "p + 8", "(M2C_FIELD(a, u8 *, 0x74C) * 4) + M2C_FIELD(a, s32 *, 0x238)"])
        cast = rng.choice(["", "", "(f32) ", "(float)  "])
        form = rng.choice([
            f"t = {cast}*({word} *)({addr});",
            f"t = {cast}*({word} *){rng.choice(['p', 'q'])};",
            f"t = {cast}M2C_FIELD(src, {word} *, 0x10);",
            f"u = {cast}*({word} *)({addr});",
            f"D = *({word} *)(p + 4) * k;",
            f"D = (f32) ((a - k) * *({word} *)({addr}));",
            f"D = k / *({word} *)({addr});",
            f"D = k + *({word} *)({addr});",
            f"D = (*(({word} *) ({addr}))) * k;",
            f"D = *({word} *)p * k;",
            f"D = *({word} *)p(2) / k;",
            f"x = k * *({word} *)q - 1;",
            "*out = t;",
        ])
        lines.append("    " + form)
    decls = "".join(f"    {d};\n" for d in rng.sample([f"{kind} t", "f32 u", "f32 *out", "u32 i", "s32 x"], rng.randint(1, 4)))
    if rng.random() < .1:
        decls += "    // f32 t;\n"
    src = f"void f(s32 src, f32 k) {{\n{decls}\n" + "\n".join(lines) + "\n}\n"
    asm = rng.choice(["", "", "lwc1       $fv0, 0x0($v0)\nswc1       $fv0, 0x0($v1)\n", "lwc1 $f0, 0($a0)\ncvt.s.w $f0, $f0\n",
                      "lw $v0, 0($a0)\n", "lwc1 $f0, 0($a0)\ncvt.s.w $f0, $f0\ncvt.s.w $f1, $f1\n"])
    return [src, rng.choice(["f"] * 15 + ["g"]), asm]


FUNCTIONS = {"float_word_load_retype.variants": args}
