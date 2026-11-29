"""Generators for inline_scheduling_repairs: bounds tests, field loads, float products, sums, array addresses, swaps and do loops."""
from decomprepair import inline_scheduling_repairs as _m

STMTS = [
    "if (a < 10) { g(); }", "if (b > 0x20) { g(); }", "if (a < (5)) { x = 1; }", "if (c > -3) { g(); }", "if (a < 2147483648) { g(); }", "if (a < 4u) { g(); }",
    "if (a > 1 && b > 2 && c > 3) { g(); }", "a = *p;", "b = *(p + 1);", "a = *p++;", "a = *f(p);", "c = *(q->x);",
    "d = d * 2.5f;", "d = e * 1.5f;", "x = a + b;", "x = a * b;", "x = a + 3;", "y = x + 0x10;", "h(&arr[0]);", "h(&arr[0], &arr[0]);", "h(&arr[0], b);",
    "a = b; c = a2;", "a = b + 1; c = a2 * 2;", "a = b; a2 = a;", "a = x2; b = x3;", "do { a = b + 1; g(); } while (c);", "do { a = b; c = c + 1; } while (c < 3);",
    "do { a = b; b = 2; } while (c);", "do { a = b; if (c) break; } while (1);", "g();", "x = y;", "while (a < 3) { a = a + 1; }", "do { a = b; a++; } while (c);",
]


def args(rng):
    stmts = [rng.choice(STMTS) for _ in range(rng.randint(1, 5))]
    ty = rng.choice(["int", "int", "int", "s32", "signed int", "u32", "short"])
    decls = f"    {ty} a, b, c, a2, x, y, x2, x3;\n" if rng.random() < .5 else "".join(f"    {ty} {v};\n" for v in "a b c a2 x y x2 x3".split())
    decls += rng.choice(["    float d, e;\n", "    f32 d;\n    f32 e;\n", "    float d, e;\n"])
    decls += rng.choice(["    int arr[4];\n", "    s32 arr[8];\n", "    float arr[2];\n", ""])
    decls += rng.choice(["    int *p, *q;\n", "    s32 *p;\n", ""])
    src = "void f(void) {\n" + decls + "    ".join(["    " + s + "\n" for s in stmts]) + "}\n"
    r = rng.random()
    if r < .05:
        src = src.replace("{\n", "{\n    volatile int v;\n", 1)
    elif r < .08:
        src = "static __inline__ int __repair_inline(int a, int b) { return a < b; }\n" + src
    elif r < .1:
        src = src.replace("a = ", "a = &a; a = ", 1)
    header = rng.choice(["", "", "", "#define h(x) 1\n", "typedef int s32;\n"])
    return [src, "f" if rng.random() < .97 else "g", header]


def literal(rng):
    return [rng.choice(["5", " 5 ", "(5)", "-3", "- 3", "0x10", "0xFFFFFFFF", "2147483647", "2147483648", "-2147483648", "5u", "5L", "((5))", "", "0x", "09", "1_0", "12345678901234567890123456789012345678901234567890"])]


FUNCTIONS = {"inline_scheduling_repairs.variants": args, "inline_scheduling_repairs.singles": args, "inline_scheduling_repairs.comparison_literal": literal}
