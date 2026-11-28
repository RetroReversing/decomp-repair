"""Generators for guarded_call_result_copy: `p = alloc(); *slot = p; if (p != NULL) { ...p->a... }` with declared pointer locals."""
NAME = "func_80001234"
GUARDS = ["if (p != NULL) {", "if (p != NULL) {", "if (p != 0) {", "if (p) {", "if ( p ) {", "if (p == NULL) {", "if (q != NULL) {", "while (p) {"]
INNER = ["p->a = 1;", "p->b = p->c;", "foo(p);", "p->a = 1;", "foo(p, p);", "p = next;", "x = &p;", "p++;", "p += 4;", "y = p;", "q = 3;", "p->d == p;", "if (p == 0) { z(); }", "w.p = 1;"]
PRE = ["*slot = p;", "x = 1;", "foo(1);", "*slot = p;", "r = p;", "y = {", "}"]


def variants(rng):
    decl = rng.choice(["    s32 *p;\n", "    s32 *p;\n", "    s32 *p;\n", "    struct Foo *p;\n", "    u8 * p ;\n", "    s32 p;\n", "    unsigned   int *p;\n", "\tvoid *p;\n", ""]) + \
        rng.choice(["", "    s32 *q;\n", "    s32 p_copy;\n"])
    lines = ["    p = %s(%s);\n" % (rng.choice(["alloc", "make"]), rng.choice(["1", "a, b", ""]))]
    for _ in range(rng.randint(0, 2)):
        lines.append("    " + rng.choice(PRE) + "\n")
    lines.append("    " + rng.choice(GUARDS) + "\n")
    for _ in range(rng.randint(0, 4)):
        lines.append("        " + rng.choice(INNER) + "\n")
    lines.append("    }\n")
    if rng.random() < .3:
        lines.append("    q = " + rng.choice(["a", "b"]) + "(2);\n    if (q) {\n        q->x = q->y;\n    }\n")
    head = rng.choice(["void %s(void) {", "s32 %s(void)\n{"]) % NAME
    return ["".join(rng.choice(["", "", "int zz;\n"])) + head + "\n" + decl + "".join(lines) + "}\n", NAME if rng.random() < .96 else "other"]


FUNCTIONS = {"guarded_call_result_copy.variants": variants}
