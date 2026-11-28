"""Generators for goto_table_base_hoist (tests/module_diff.py)."""

NAMES = ["step", "func_8000C000", "loop_fn"]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    base_ty = rng.choice(["u8", "s8", "char", "void"])
    ext_ty = rng.choice(["unsigned char", "signed char", "char", "u8", "s8", "s32"])
    n_loops = rng.choice([1, 1, 1, 2, 5])
    decls = [f"    {base_ty} *base{i};" for i in range(n_loops)]
    if rng.random() < 0.12:
        decls.append("    u8 *base0;")
    blocks = []
    for i in range(n_loops):
        lbl = rng.choice([f"loop{i}", f"loop{i}", "case", "default"])
        prefix = rng.choice(["", "", "    work();\n", f"    x = base{i}[0];\n", "    READ(x);\n"])
        nested_wrap = ("    {\n", "    }\n") if rng.random() < 0.12 else ("", "")
        tail_else = " else { stop(); }" if rng.random() < 0.1 else ""
        inner_lbl = "        inner:\n" if rng.random() < 0.1 else ""
        unbraced = "    if (k)\n" if rng.random() < 0.1 else ""
        blocks.append(
            f"{unbraced}    {lbl}: {{\n{inner_lbl}{prefix}{nested_wrap[0]}"
            f"        base{i} = gTable;\n{nested_wrap[1]}"
            f"        use(base{i}[k]);\n    }} if (k--) goto {lbl};{tail_else}"
        )
    extra = rng.choice(["", "", f"    take(&base0);\n", "    base0++;\n", "    goto loop0;\n", "    p = &&loop0;\n"])
    src = (
        f"extern {ext_ty} gTable[];\n"
        f"void {fn}(s32 k) {{\n" + "\n".join(decls) + "\n" + "\n".join(blocks) + f"\n{extra}}}\n"
    )
    r = rng.random()
    if r < 0.2:
        return [src, name]
    if r < 0.28:
        return [src, name, None]
    hdr = rng.choice(["", "#include_next <x.h>\n", "#define READ(x) (x)\n", "#define base0 y\n", "/* ok */"])
    if r < 0.45:
        return [src, name, hdr]
    fl = rng.choice([None, [], ["-O1"], ["-Wp,-MD"], ["@flags.rsp"]])
    return [src, name, hdr, fl]


FUNCTIONS = {"goto_table_base_hoist.variants": args}
