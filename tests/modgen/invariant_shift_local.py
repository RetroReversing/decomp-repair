"""Generators for invariant_shift_local (tests/module_diff.py): loops with `1 << x` and `(1 << x) - 1`."""


def expr(rng):
    x = rng.choice(["bits", "c", "n"])
    return rng.choice([f"((1 << {x}) - 1)", f"(1 << {x})", f"1 << {x}", f"( 1 <<{x}) -1", f"((1 << {x}) - 1)", f"(1 << {x})", f"x[1 << {x}]", f"(1<<{x})", f"0x1 << {x}"])


def inner(rng):
    stmts = [f"a[j] = b[j] & {expr(rng)};" if rng.random() < .8 else f"a[j] = {expr(rng)};"]
    if rng.random() < .5:
        stmts.append(f"b[j] |= {expr(rng)};")
    if rng.random() < .2:
        stmts.append(rng.choice(["bits--;", "n = 3;", "++bits;", "foo(&bits);", "c++;", "bits += 1;", "p = &n;"]))
    stmts.append("j++;")
    return " ".join(stmts)


def args(rng):
    head = rng.choice(["do {\n        u32 j = 0;\n        %s\n        c++;\n    } while (c < 16);",
                       "while (c < 16) {\n        u32 j = 0;\n        %s\n        c++;\n    }",
                       "for (c = 0; c < 16; c++) {\n        u32 j = 0;\n        %s\n    }"])
    loop = rng.choice(["do {\n            %s\n        } while (j < n);", "while (j < n) {\n            %s\n        }",
                       "for (; j < n;) {\n            %s\n        }", "while (j < n)\n            %s"])
    body = head % (loop % inner(rng))
    pre = rng.choice(["    c = 1;\n", "    c = 1;\n    bits = c;\n", "    c = 1;\n    n++;\n", ""])
    src = f"void f(u32 *a, u32 *b, u32 bits, u32 n) {{\n    u32 i;\n    u32 c;\n{pre}    {body}\n}}\n"
    if rng.random() < .05:
        src = src.replace("u32 i;", "u32 inv_mask; u32 inv_bit;")
    if rng.random() < .04:
        src = "#define Q 2\n" + src.replace("{\n    u32 i;", "{\n#define Z\n    u32 i;")
    return [src, rng.choice(["f"] * 15 + ["g"])]


FUNCTIONS = {"invariant_shift_local.variants": args}
