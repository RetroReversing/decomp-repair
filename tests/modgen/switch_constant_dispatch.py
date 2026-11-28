"""Generators for switch_constant_dispatch (tests/module_diff.py). The Rust answers only the early `[]` guards; a source that
reaches pycparser is `ni` (the real Python answer, a repair or `[]`, is kept)."""
from decomprepair import switch_constant_dispatch as _m

NAME = "f"
SWITCH = ("        switch (sel) {\n        case 0:\n            a = 1;\n            break;\n        case 1:\n            a = 2;\n            break;\n"
          "        case 2:\n            a = 3;\n            break;\n        case 3:\n            a = 4;\n            break;\n        }\n")


def variants(rng):
    body = "    unsigned int sel;\n    int a;\n    int i;\n    for (i = 0; i < 4; i++) {\n" + SWITCH + "    }\n"
    extra = ""
    r = rng.random()
    if r < .08:
        body = body.replace("i < 4;", "i < 4; /* \\\n */")
    elif r < .14:
        body += "    asm(\"nop\");\n"
    elif r < .2:
        body += "    x = __builtin_expect(1, 1);\n"
    elif r < .26:
        extra += "#include <stdio.h>\n"
    elif r < .32:
        extra += "#ifdef X\nint q;\n#endif\n"
    elif r < .38:
        extra += "#define sel 3\n"
    elif r < .44:
        extra += "#define OK 1\n"
    elif r < .5:
        body += "    y = (({ 1; }));\n"
    elif r < .55:
        body += "    int __repair_switch_one;\n"
    elif r < .6:
        body += "    z = (x ?? y);\n"
    elif r < .64:
        body += "    #define int long\n"
    head = "void %s(void) {\n" % NAME
    src = extra + head + body + "}\n"
    if rng.random() < .1:
        src = "namespace n { " + src + " }"
    if rng.random() < .08:
        src = "class K;\n" + src
    header = rng.choice(["", "", "typedef int T;\n", "#define H 1\n", "#include <a.h>\n", "int g;\n"])
    language = rng.choice(["c", "c", "c", "c", "cpp", None])
    bits = rng.choice([32, 32, 32, 16, None])
    return [src, NAME if rng.random() < .95 else "nothere", header, language, bits]


FUNCTIONS = {"switch_constant_dispatch.variants": variants}
WRAPPERS = {"switch_constant_dispatch.variants": lambda s, n, h, language, bits: _m.variants(s, n, h, language=language, int_bits=bits)}
