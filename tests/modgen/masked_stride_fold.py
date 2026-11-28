"""Generators for masked_stride_fold (tests/module_diff.py): fold staged masked halfword strides."""
from . import common

NAMES = ["func_80001000", "step_state", "missing"]
BLOCKED = ["-DFOO", "-include", "-imacros", "-Wp,-MD", "-Xpreprocessor", "@resp"]


def variants(rng):
    fn = rng.choice(NAMES)
    if rng.random() < 0.04:
        return [common.c_text(rng, 12), fn]

    n_sites = rng.randint(1, 10) if rng.random() < 0.2 else rng.randint(1, 3)
    param_type = rng.choice(["s32", "int"])
    arg = rng.choice(["idx", "state", "mode"])
    lines = []
    for k in range(n_sites):
        temp = f"t{k}"
        mask = rng.choice(["0xFFFF", "0xffff"])
        indent = rng.choice(["    ", "\t", ""])
        use_expr = f"(((({temp} + ({arg} & {mask})) * 8) + ({arg} & {mask})) * 4)"
        assign = f"{temp} = ({arg} & {mask}) * 2;"
        mode = rng.randrange(14)
        if k == 0 and mode == 0:
            lines.append(f"    if (cond) {{ s32 {temp}; {assign} out += {use_expr}; }}")
        elif mode == 1:
            lines.append(f"    {{\n        s32 {temp};\n{indent}{assign}\n        out += {use_expr};\n    }}")
        elif mode == 2:
            lines.append(f"    {{ s32 {temp}; }}\n{indent}{assign}\n    out += {use_expr};")
        elif mode == 3:
            lines.append(f"    s32 other_{k}, {temp};\n{indent}{assign}\n    out += {use_expr};")
        elif mode == 4:
            lines.append(f"    s32 {temp};\n    {{ s32 {temp}; }}\n{indent}{assign}\n    out += {use_expr};")
        elif mode == 5:
            lines.append(f"    s32 {temp};\n{indent}{assign}\n    out += {use_expr};\n    extra = {temp};")
        elif mode == 6:
            lines.append(f"    s32 {temp};\n{indent}{assign}")
            if rng.random() < 0.5:
                lines.append(f"    out += {use_expr} + {use_expr};")
        else:
            lines.append(f"    s32 {temp};\n{indent}{assign}\n    out += {use_expr};")

    if rng.random() < 0.1:
        lines.append(
            rng.choice(
                [
                    f"    {arg}++;",
                    f"    ++{arg};",
                    f"    {arg} += 1;",
                    f"    take(&{arg});",
                    "    take(&t0);",
                    "    volatile s32 v = 0;",
                    "    _Atomic s32 v = 0;",
                    "    asm(\"nop\");",
                    "    __builtin_expect(cond, 1);",
                    "    s32 nested(s32 x) { return x; }",
                    "    #ifdef FOO\n    return 0;\n    #endif",
                ]
            )
        )

    def_name = "func_80001000" if fn == "missing" else fn
    prelude = "typedef int s32;\n" if rng.random() < 0.85 else ""
    if rng.random() < 0.1:
        # Same-line decl directly after `{`
        t0_use = f"(((({ 't0' } + ({arg} & 0xFFFF)) * 8) + ({arg} & 0xFFFF)) * 4)"
        src = (
            f"{prelude}s32 {def_name}(s32 cond, {param_type} {arg}) {{s32 t0;\n"
            f"    s32 out = 0;\n    t0 = ({arg} & 0xFFFF) * 2;\n    out += {t0_use};\n"
            + "\n".join(lines[1:])
            + "\n    return out;\n}\n"
        )
    else:
        src = (
            f"{prelude}s32 {def_name}(s32 cond, {param_type} {arg}) {{\n    s32 out = 0;\n"
            + "\n".join(lines)
            + "\n    return out;\n}\n"
        )

    hdr = ""
    if rng.random() < 0.2:
        hdr = rng.choice(
            [
                "#include <stddef.h>\n",
                "#define s32 int\n",
                "typedef short s32;\n",
                f"#define {fn} other\n",
                "#define t0 x\n",
                "volatile s32 g_v;\n",
                "typedef signed int s32;\n",
            ]
        )

    args = [src, fn]
    r = rng.random()
    if r < 0.15:
        return args
    if r < 0.22:
        args.append(None)
        if rng.random() < 0.5:
            args.append([rng.choice(["-DFOO", "-O1"])])
        return args
    args.append(hdr)
    if rng.random() < 0.25:
        return args
    fr = rng.random()
    if fr < 0.12:
        args.append(None)
    elif fr < 0.26:
        args.append([rng.choice(BLOCKED)])
    elif fr < 0.32:
        args.append(["-O1", None])
    elif fr < 0.38:
        args.append(["-DFOO", None])
    else:
        args.append(["-O1"])
    return args


FUNCTIONS = {"masked_stride_fold.variants": variants}
