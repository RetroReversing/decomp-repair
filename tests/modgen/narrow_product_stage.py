"""Generators for narrow_product_stage (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_8000A000", "step"]


def source(rng, name):
    if rng.random() < 0.04:
        return common.c_text(rng, 20)
    if rng.random() < 0.12:
        terms = " + ".join(f"(idx * {k + 2})" for k in range(10))
        return (
            "/* é */\n"
            f"int {name}(int base, int a) {{\n"
            "    u8 idx;\n"
            "    idx = (u8)a;\n"
            "    base = base + 1;\n"
            f"    return z = f({terms});\n"
            "}\n"
        )
    if rng.random() < 0.06:
        terms = " + ".join(f"(idx * {k + 2})" for k in range(10))
        return (
            "/* é */\n"
            f"int {name}(int base, int a) {{\n"
            "    u8 idx;\n"
            "    idx = (u8)a;\n"
            "    base = base + 1;\n"
            f"    z = f({terms});\n"
            "    return z;\n"
            "}\n"
        )
    pre = rng.choice([
        "typedef unsigned char u8;\n",
        "typedef unsigned char u8;\n",
        "typedef unsigned char u8;\n",
        "typedef int u8;\n",
        "#define u8 int\n",
        "#define M 1 \\\n  + 2\n",
        "#define int s32\n",
        "#define __repair_product x\n",
        f"#define {name} g\n",
    ])
    decl_ty = rng.choice(["u8", "unsigned char", "u8", "unsigned  char"])
    var = rng.choice(["idx", "b", "idx"])
    factor = rng.choice(["2", "0x178", "8388607", "010", "0", "1", "8388608", "0x800000", "0x10", "9" * 4305])
    mode = rng.choice(["ok"] * 8 + [
        "pp_body", "asm_body", "setjmp_body", "nested_fn", "unclosed",
        "inner_decl", "shadow", "addr", "two_writes", "zero_writes",
        "plus_eq", "unbraced", "no_run", "no_call", "existing_local", "macro_use",
    ])
    extra_pre = "#define USE_M 1\n" if mode == "macro_use" else ""
    body_lines = []
    if mode == "inner_decl":
        body_lines.append(f"    {{\n        {decl_ty} {var};\n        {var} = (u8)a;\n    }}")
    else:
        body_lines.append(f"    {decl_ty} {var};")
    if mode == "pp_body":
        body_lines.append("#if 1\n    a = 1;\n#endif")
    if mode == "asm_body":
        body_lines.append('    asm("nop");')
    if mode == "setjmp_body":
        body_lines.append("    setjmp(buf);")
    if mode == "nested_fn":
        body_lines.append("    void inner(void) {}")
    if mode == "shadow":
        body_lines.append(f"    {{\n        int {var};\n        use({var});\n    }}")
    if mode == "existing_local":
        body_lines.append("    int __repair_product;")
    if mode == "macro_use":
        body_lines.append("    a = USE_M;")
    if mode == "unbraced":
        body_lines.append(f"    if (a)\n        {var} = (u8)a;")
    elif mode == "plus_eq":
        body_lines.append(f"    {var} += 1;")
    elif mode == "zero_writes":
        body_lines.append(f"    use({var});")
    else:
        body_lines.append(f"    {var} = (u8)a;")
    if mode == "two_writes":
        body_lines.append(f"    {var} = 2;")
    if mode == "addr":
        body_lines.append(f"    use(&({var}));")
    if mode != "no_run":
        body_lines.append("    a = a + 1;\n    b_tmp = a;")
    if mode == "no_call":
        body_lines.append(f"    return ({var} * {factor});")
    else:
        body_lines.append(f"    out = helper(({var} * {factor}) + 1);")
        body_lines.append("    return out;")
    end = "" if mode == "unclosed" else "}\n"
    return f"{pre}{extra_pre}/* é */\nint {name}(int a, int out, int b_tmp) {{\n" + "\n".join(body_lines) + "\n" + end


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.94 else "other"
    a = [source(rng, fn), name]
    if rng.random() < 0.7:
        hdr = rng.choice([
            "", "", "", "", "",
            "/* é */",
            "#define H 1 \\\n  + 2",
            None,
            '#include "x.h"',
            "#include_next <x.h>",
            '#import "x.h"',
            "/* __LINE__ */ int z = __LINE__;",
            "typedef unsigned char u8;",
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


FUNCTIONS = {"narrow_product_stage.variants": args}
