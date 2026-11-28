"""Generators for masked_comma_copy (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80007000", "state"]


def source(rng, name):
    if rng.random() < 0.04:
        return common.c_text(rng, 20)
    if rng.random() < 0.12:
        decls = "\n".join(f"    s32 c{k};" for k in range(9))
        uses = "\n".join(
            f"    if (x) {{ x = (use(), c{k} = arg & 0xff, 2); }}\n    use(c{k});"
            for k in range(9)
        )
        return f"/* é */\nvoid {name}(s32 arg, int x) {{\n{decls}\n{uses}\n}}\n"
    pre = rng.choice([
        "typedef signed int s32;\n",
        "typedef signed int s32;\n",
        "#define OTHER 1 \\\n    + 2\n",
        "typedef char s32;\n",
    ])
    pty = rng.choice(["s32", "int", "s32", "int", "u32"])
    lty = rng.choice(["s32", "int", "s32", "int", "u8"])
    mask1 = rng.choice(["0xFF", "0xff", "0xFFFF", "0xffff", "255", "65535"])
    mask2 = mask1 if rng.random() < 0.9 else rng.choice(["0xFF", "0xFFFF"])
    local = rng.choice(["copy", "tmp", "copy", "tmp", "arg"])
    mut = rng.choice([""] * 6 + ["    arg++;\n", "    use(&arg);\n", f"    use(&{local});\n", f"    {local} += 1;\n"])
    nested = f"    {{\n        int {local};\n        use({local});\n    }}\n" if rng.random() < 0.12 else ""
    nested_fn = "    void inner(void) {}\n" if rng.random() < 0.06 else ""
    pp_bad = rng.choice([""] * 6 + ["#if 1\n    x = 1;\n#endif\n", "    volatile s32 v = 0;\n", "    asm(\"nop\");\n"])
    if rng.random() < 0.75:
        comma = f"    if (x) {{ x = (use(), {local} = arg & {mask2}, 2); }}\n"
    elif rng.random() < 0.6:
        comma = f"    if (x && ({local} = arg & {mask2}, 2)) {{ x = 1; }}\n"
    else:
        comma = ""  # statement-only
    stmt = f"    {local} = arg & {mask1};\n" if rng.random() < 0.7 or not comma else ""
    read = f"    use({local});\n" if rng.random() < 0.92 else ""
    closing = "" if rng.random() < 0.06 else "}\n"
    return (f"{pre}/* é */\nvoid {name}({pty} arg, int x) {{\n"
            f"    {lty} {local};\n{nested}{nested_fn}{pp_bad}{stmt}{comma}{mut}{read}{closing}")


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.94 else "other"
    a = [source(rng, fn), name]
    if rng.random() < 0.6:
        hdr = rng.choice([
            "", "", "", "", "", "",
            "/* é */", "#define FOO 1 \\\n  + 2", None,
            "#include \"x.h\"", "#include_next <x.h>", "#import \"x.h\"",
            "#define copy other", "#define arg other", "typedef int s32;",
        ])
        a.append(hdr)
        if rng.random() < 0.6:
            flg = rng.choice([
                None, [], ["-O1", "-G0"], ["-O2"],
                ["-DFOO=1"], ["-include", "a.h"], ["-imacros", "b.h"],
                ["-Wp,foo"], ["-Xpreprocessor", "-DFOO"], ["@flags"],
            ])
            a.append(flg)
    return a


FUNCTIONS = {"masked_comma_copy.variants": args}
