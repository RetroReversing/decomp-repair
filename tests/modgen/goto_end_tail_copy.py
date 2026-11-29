"""Generators for goto_end_tail_copy: void functions whose last block follows a label that earlier gotos jump to."""
from decomprepair import goto_end_tail_copy as _m


def args(rng):
    ret = rng.choice(["void"] * 14 + ["int", "void *"])
    runs = rng.choice([
        "        show(buf, y, a);",
        "        fmt(buf, text);\n        y = 0xB4;\n        show(buf, y, a);",
        "        h(a);\n        return;",
        "        s32 q = 1;\n        h(q);",
        "        h(a); k(a);",
        "        if (a) { h(1); }\n        h(a);",
        "        while (a) { a--; }",
        "        h(a);\n        goto other;",
    ])
    form = rng.random()
    if form < .3:
        body = f"""    if (G == 0) {{
        if (G2 == 1) {{
            fmt(buf, &A);
            y = 0xC8;
            goto draw;
        }}
        if (G2 == 2) {{
            text = &B;
            goto print;
        }}
        if (G2 == 3) {{
            text = &C;
print:
            fmt(buf, text);
            y = 0xB4;
draw:
{runs}
        }}
    }}
"""
    elif form < .55:
        body = f"    if (a) goto end;\n    g();\n    if (a > 1) {{\nend:\n{runs}\n    }}\n"
    elif form < .7:
        body = f"    if (a) {{ goto end; }}\n    g();\nend:\n{runs}\n"
    elif form < .8:
        body = f"    if (a) {{ goto end; }}\n    if (a > 1) {{\nend:\n{runs}\n    }}\n    k();\n"
    elif form < .88:
        body = f"    for (;;) {{\n        if (a) {{ goto end; }}\n        g();\nend:\n{runs}\n    }}\n"
    elif form < .94:
        body = f"    if (a) {{\n        int b = 2;\n        g(b);\n        goto end;\n    }}\nend:\n    h(b);\n"
    else:
        body = f"    switch (a) {{\n    case 1:\n        goto end;\n    default:\n        g();\n    }}\nend:\n{runs}\n"
    if rng.random() < .1:
        body = body.replace("goto ", "  goto ", 1)
    pre = "    u8 buf[0x100];\n    s32 y;\n    u8 *text;\n"
    src = f"{ret} f(s32 a) {{\n{pre}\n{body}}}\n"
    if rng.random() < .05:
        src = src.replace("g();", "asm(\"nop\");")
    if rng.random() < .04:
        src = src.replace("{\n", "{\n#ifdef X\n#endif\n", 1)
    return [src, "f" if rng.random() < .97 else "g"]


FUNCTIONS = {"goto_end_tail_copy.variants": args}
