"""Generators for hoisted_invariant_inline (tests/module_diff.py): m2c's `temp_s1 = arg1 - 1;` before a loop, read inside it."""


def args(rng):
    params = ["s32 *arg0", "u32 arg1", "u32 arg2", "u32 arg3"]
    if rng.random() < .1:
        params = ["void"]
    values = ["arg1 - 1", "(u32) arg2 >> 1", "arg3", "arg1 + arg2", "5", "0x10", "arg1 * 2", "f(arg1)", "arg0->x", "arg0[1]", "*arg0", "arg1 + 1.0f", "arg1 << 2", "(f32) arg1",
              "(arg1 - 1) * (arg2 + 3)", "arg1 & 0xFF", "var_t5"]
    locals_ = rng.sample(["temp_s1", "sp14", "temp_s0", "var_a"], rng.randint(1, 3))
    decls = "".join(f"    u32 {l};\n" for l in locals_ + ["var_t4", "var_t5"] if rng.random() < .93)
    assigns = [f"    {l} = {rng.choice(values)};" for l in locals_]
    if rng.random() < .1:
        assigns[0] = "    " + locals_[0] + " += 1;"
    loop_kind = rng.choice(["do", "while", "for", "none"])
    reads = [rng.choice([f"var_t4 = {l} + 1;", f"if ({l} < var_t4) {{ var_t4 = {l}; }}", f"*arg0 = var_t4 + {l};", f"g({l});", f"h(&{l});", f"{l} = 2;"]) for l in locals_ for _ in range(rng.randint(0, 2))]
    if rng.random() < .1:
        reads.append("goto end;")
    inner = "\n".join("        " + r for r in reads) + "\n        var_t5 += 2;"
    if loop_kind == "do":
        loop = f"    do {{\n{inner}\n    }} while (var_t5 < arg1);"
    elif loop_kind == "while":
        loop = f"    while (var_t5 < arg1) {{\n{inner}\n    }}"
    elif loop_kind == "for":
        loop = f"    for (var_t5 = 0; var_t5 < arg1; var_t5++) {{\n{inner}\n    }}"
    else:
        loop = "    " + "\n    ".join(reads)
    if rng.random() < .15:
        assigns.append("    arg1 -= 1;")
    pre = "    var_t5 = arg3;\n" if rng.random() < .7 else ""
    if rng.random() < .1:
        assigns = assigns[::-1]
    body = pre + "\n".join(assigns) + "\n" + loop
    if rng.random() < .1:
        body = body.replace("    ", "    volatile ", 1) if rng.random() < .5 else body + "\n    asm(\"nop\");"
    src = f"void f({', '.join(params)})\n{{\n{decls}\n{body}\n}}\n"
    return [src, rng.choice(["f"] * 20 + ["g"]), rng.choice(["", "", "int x;"])]


FUNCTIONS = {"hoisted_invariant_inline.variants": args}
