"""Generators for formatter_repairs: printf-formatter-shaped C (condition loads, flag loops, tails, scalar initialisations)."""
import random


def macro(rng):
    return rng.choice([
        "#define PUT(c, p) do { if (c) *p++ = 1; else *p++ = 2; } while (0)",
        "#define OUT(f, x) do { if (f) g(x); else h(x); } while (0)",
        "#define BAD(f, x) do { if (f) g(x); else h(x); } while (0) \\\n",
        "#define TOK(a, b) do { if (a) a##b; else b; } while (0)",
    ])


def piece(rng, i):
    ind = "    "
    k = rng.random()
    if k < .16:
        return f"{ind}c = *s++;\n{ind}if (c == {rng.choice(['0', '37', 'x'])}) {{ n++; }}"
    if k < .24:
        return f"{ind}c = *s;\n{ind}if (c != 0) {{ n++; }}"
    if k < .38:
        return f"{ind}PUT(n, s);" if rng.random() < .8 else f"{ind}x = PUT(n, s);"
    if k < .5:
        cont = rng.choice(["continue;", "break;", "continue;"])
        return (f"{ind}for (;;) {{\n{ind*2}c = *s++;\n{ind*2}switch (c) {{\n{ind*2}case 1: n++; {rng.choice(['continue;', 'break;'])}\n"
                f"{ind*2}default: {cont}\n{ind*2}}}\n{ind*2}break;\n{ind}}}")
    if k < .62:
        return f"{ind}goto L{i};\n{ind}x = 1;\nL{i}:\n{ind}a = b + 1;\n{ind}n = 2;\n{ind}goto done;"
    if k < .74:
        return f"{ind}n = {rng.choice(['0', '1'])};\n{ind}*s++ = 1;\n{ind}*s++ = {rng.choice(['2', 'n'])};"
    if k < .86:
        return f"{ind}n = 0;\n{ind}m = 1;"
    return f"{ind}if (x) {{ goto L{i}; }}"


def args(rng):
    ind = "    "
    decls = rng.choice([f"{ind}int a, b, c;\n{ind}char x, m, n;\n", f"{ind}int c;\n{ind}int n;\n{ind}int m;\n{ind}char *s;\n",
                        f"{ind}s32 c, n, m;\n{ind}u8 *s;\n", f"{ind}volatile int c;\n{ind}int n, m;\n"])
    head = "\n".join(macro(rng) for _ in range(rng.randint(0, 2)))
    body = "\n".join(piece(rng, i) for i in range(rng.randint(1, 5)))
    src = (head + "\n" if head else "") + "int func_80001(char *s) {\n" + decls + body + "\ndone:\n" + ind + "return n;\n}\n"
    if rng.random() < .05:
        src = src.replace("int func_80001", "int func_80001(void); int func_80001", 1)
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"formatter_repairs.variants": args}
