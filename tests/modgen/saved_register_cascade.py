"""Generators for saved_register_cascade: a loop-heavy m2c function with the five source shapes."""


def args(rng):
    ind = "    "
    parts = []
    decls = ["u16 mask_lo;", "s32 mask_hi;", "s32 var_a0;", "s32 sp166;", "u8 b;", "s32 callResult_x;", "s16 h;", "s32 *p;"]
    if rng.random() < .8:
        parts.append(rng.choice(["if ((f(a, b) << 0x18) != 0) { g(1); }", "if ((f(p) << 0x18) != 0) { g(2); }", "if ((if(a) << 0x18) != 0) { g(3); }"])
                     if rng.random() < .5 else "if ((f(a, b) << 0x18) != 0) { g(1); }\n" + ind + "if ((h2(c) << 0x18) != 0) { g(2); }")
    if rng.random() < .6:
        parts.append(rng.choice(["mask_lo = v & 0xFF;\n" + ind + "mask_hi = v & 0xFF00;", "mask_hi = v & 0xFF;\n" + ind + "mask_lo = v & 0xFF00;", "b = v & 0xFF;\n" + ind + "h = v & 0xFF00;"]))
    loop_body = []
    if rng.random() < .7:
        loop_body.append("var_a0 = sp166;")
        loop_body.append(rng.choice(["foo(var_a0);", "x = var_a0 + 1;", ""]))
        loop_body.append(rng.choice(["sp166 = obj->verts;", "sp166 = other(sp166);", "sp166 = 5;", "sp166 += 1;"]))
        loop_body.append(rng.choice(["bar(sp166);", "y = sp166;"]))
    if rng.random() < .7:
        loop_body.append(rng.choice(["if (c) { foo(p); bar(*p); }", "if (c) { *p = 1; } else { z = 0; }", "if (c) { p += 1; }", "if (c) { u = p[0]; }"]))
        loop_body.append(rng.choice(["p += 3;", "p += 0x10;", "k += 4;", "p++;"]))
    if rng.random() < .5:
        loop_body.append("L1:")
        loop_body.append("t = *p;")
        loop_body.append(rng.choice(["if (c2) { u = 1; continue; }", "if (c2) { u = 1; goto L1; }", "if (c2) { u = 1; }"]))
        loop_body.append("q += 1;")
        loop_body.append(rng.choice(["if (z) { goto L1; }", "if (z) goto L1;", "if (z) { foo(); }"]))
    wrap = rng.choice(["do {\n%s\n} while (n--);", "while (n) {\n%s\n}", "for (i = 0; i < 4; i++) {\n%s\n}", "%s"])
    inner = "\n".join(ind + x for x in loop_body if x)
    loop = wrap % inner if "%s" in wrap else wrap
    body = "\n".join(ind + x for x in parts) + "\n" + (loop if loop_body else "")
    d = "\n".join(ind + x for x in decls)
    src = f"void func_80001(int a, int v) {{\n{d}\n{body}\n}}\n"
    if rng.random() < .05:
        src = src.replace("{", "{ #", 1) if False else src
    return [src, rng.choice(["func_80001"] * 19 + ["other"])]


FUNCTIONS = {"saved_register_cascade.variants": args}
