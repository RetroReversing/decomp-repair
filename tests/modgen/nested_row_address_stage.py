"""Generators for nested_row_address_stage (tests/module_diff.py): stage row address in nested call."""
from . import common

NAMES = ["func_80002000", "draw_tile", "missing"]
BLOCKED = ["-DFOO", "-include", "-imacros", "-Wp,-MD", "-Xpreprocessor", "@resp"]


def variants(rng):
    fn = rng.choice(NAMES)
    if rng.random() < 0.04:
        return [common.c_text(rng, 12), fn]

    n_sites = rng.randint(1, 8) if rng.random() < 0.2 else rng.randint(1, 3)
    decls = []
    stmts = []
    for k in range(n_sites):
        base = f"ptr{k}"
        off = f"off{k}"
        col = f"col{k}"
        decls.append(f"    u8 *{base};\n    s32 {off};\n    s32 {col};")
        indent = rng.choice(["    ", "\t", ""])
        mode = rng.randrange(12)
        if mode < 3:
            expr = f"{col} + ({off} + {base})"
        elif mode < 6:
            expr = f"{off} + ({base})"
        elif mode == 6:
            # Matches both row_pattern and column_pattern!
            expr = f"{col} + ({off} + ({base}))"
        elif mode == 7:
            # Bad RHS (sizeof / ++ / ternary / &&)
            bad = rng.choice(
                [
                    f"sizeof({off}) + outer(inner({off} + ({base})))",
                    f"outer(inner({off}++ + ({base})))",
                    f"cond ? outer(inner({off} + ({base}))) : 0",
                    f"outer(inner({off} + ({base}))) && cond",
                ]
            )
            stmts.append(f"{indent}res = {bad};")
            continue
        elif mode == 8:
            # Function pointer call or subscript call
            bad_call = rng.choice(
                [
                    f"(*fp)(inner({off} + ({base})))",
                    f"tbl[0](inner({off} + ({base})))",
                    f"((**fp))({off} + ({base}))",
                ]
            )
            stmts.append(f"{indent}res = {bad_call};")
            continue
        elif mode == 9:
            # Prefix not ;{}
            stmts.append(f"    if (cond) res = outer(inner({off} + ({base})));")
            continue
        else:
            expr = f"{col} + ({off} + {base})"

        if k == 0 and rng.random() < 0.15:
            stmts.append(f"    if (cond) {{ res = outer(inner({expr})); }}")
        else:
            stmts.append(f"{indent}res = outer(inner({expr}));")

    if rng.random() < 0.15:
        extra = rng.choice(
            [
                "    u8 *__repair_row_address;",
                "    u8 *__repair_row_address;\n    u8 *__repair_row_address2;",
                "    { u8 *ptr0; }",
                "    u8 *x0, *ptr0;",
                "    volatile s32 v;",
                "    _Atomic s32 v;",
                "    asm(\"nop\");",
                "    x = __LINE__;",
                "    #ifdef FOO\n    return 0;\n    #endif",
            ]
        )
        stmts.append(extra)

    def_name = "func_80002000" if fn == "missing" else fn
    if rng.random() < 0.06:
        # Single-line function body (clean.find('\n', opening) == -1)
        src = f"s32 {def_name}(s32 cond) {{ u8 *ptr0; s32 off0; s32 col0; s32 res; res = outer(inner(col0 + (off0 + ptr0))); return res; }}"
    else:
        src = (
            f"s32 {def_name}(s32 cond) {{\n    s32 res = 0;\n"
            + "\n".join(decls)
            + "\n"
            + "\n".join(stmts)
            + "\n    return res;\n}\n"
        )

    hdr = ""
    if rng.random() < 0.2:
        hdr = rng.choice(
            [
                "#include <stddef.h>\n",
                "#define u8 unsigned char\n",
                f"#define {fn} other\n",
                "#define ptr0 p\n",
                "class C {};\n",
                "ns::fn();\n",
                "#define __repair_row_address r\n",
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
    if fr < 0.15:
        args.append(None)
    elif fr < 0.35:
        args.append([rng.choice(BLOCKED)])
    elif fr < 0.42:
        args.append(["-O1", None])
    elif fr < 0.48:
        args.append(["-DFOO", None])
    else:
        args.append(["-O1"])
    return args


FUNCTIONS = {"nested_row_address_stage.variants": variants}
