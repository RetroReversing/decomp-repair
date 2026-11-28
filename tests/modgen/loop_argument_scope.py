"""Generators for loop_argument_scope: hold extern/shifted call args in inner-loop block locals."""
from . import common


def args(rng):
    name = rng.choice(["draw_bg", "func_80010000", "missing"])
    if rng.random() < 0.04:
        return [common.c_text(rng, 20), name]

    externs_pool = [
        ("void *", "gImage"),
        ("s32", "gScale"),
        ("unsigned int", "gCount"),
        ("signed char", "gMode"),
        ("u32 *", "gPtr"),
    ]
    n_ext = rng.randint(1, len(externs_pool))
    chosen_ext = externs_pool[:n_ext]
    hdr_lines = []
    src_lines = []
    for t, g in chosen_ext:
        decl = f"extern {t} {g};"
        if rng.random() < 0.5:
            hdr_lines.append(decl)
        else:
            src_lines.append(decl)
    if rng.random() < 0.1:
        src_lines.append("extern u32 gScale;")

    decls = ["    s32 i;", "    s32 n;", "    s32 x;", "    unsigned int y;"]
    if rng.random() < 0.12:
        decls.append("    s32 gScale;")
    if rng.random() < 0.15:
        decls.append("    s32 gImage_held;")
        decls.append("    s32 x_shift;")

    calls_pool = [
        "draw(gfx++, gImage, x, y);",
        "rect(gfx++, x << 5, y >> 0x2);",
        "tile(gfx++, gImage, x << 3, gScale);",
        "span(gfx++, gPtr, gCount, y << 1);",
        "bump(gScale++, gImage);",
        "bump2(--x, x << 2);",
        "set_val(gCount += 1, gCount);",
        "put(gMode = 0, gMode);",
        "pair(gImage, gPtr);",
    ]
    n_calls = rng.choice([0, 1, 2, 3, 7, 8])
    inner_stmts = [f"        {rng.choice(calls_pool)}" for _ in range(n_calls)]

    loop_kind = rng.choice(["while", "for", "do", "nested", "braceless", "unclosed"])
    if loop_kind == "while":
        loop_txt = "    while (i < n) {\n" + "\n".join(inner_stmts) + "\n    }"
    elif loop_kind == "for":
        loop_txt = "    for (i = 0; i < n; i++) {\n" + "\n".join(inner_stmts) + "\n    }"
    elif loop_kind == "do":
        loop_txt = "    do {\n" + "\n".join(inner_stmts) + "\n    } while (i < n);"
    elif loop_kind == "nested":
        loop_txt = (
            "    while (n > 0) {\n"
            "        outer_call(gImage);\n"
            "        for (i = 0; i < n; i++) {\n"
            + "\n".join("    " + s for s in inner_stmts)
            + "\n        }\n    }"
        )
    elif loop_kind == "braceless":
        loop_txt = "    while (i < n)\n        draw(gfx++, gImage, x << 2);"
    else:
        loop_txt = "    while (i < n\n        draw(gfx++, gImage, x << 2);"

    fn_name = "draw_bg" if name == "missing" else name
    src = (
        "\n".join(src_lines)
        + f"\nvoid {fn_name}(s32 a, unsigned int b) {{\n"
        + "\n".join(decls)
        + "\n"
        + loop_txt
        + "\n}\n"
    )
    hdr = "\n".join(hdr_lines)

    r = rng.random()
    if r < 0.03:
        return [src, name, None]
    if r < 0.25:
        return [src, name]
    if r < 0.45:
        return [src, name, ""]
    return [src, name, hdr]


FUNCTIONS = {"loop_argument_scope.variants": args}
