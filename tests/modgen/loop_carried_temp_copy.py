"""Generator for loop_carried_temp_copy.variants (tests/module_diff.py): m2c character copiers."""
from . import common, jcommon


def case(rng):
    t, c, n = rng.choice([("t", "c", "n"), ("temp_v0", "var_v1", "cnt")])
    helper = rng.choice(["__repair_inline", "ident", "idf"])
    inline = f"inline static s8 {helper}(s8 a) {{ return a; }}\n" if rng.random() < .9 else rng.choice(
        ["", f"inline static s8 {helper}(s8 a) {{ return a + 1; }}\n", f"inline static s8 {helper}(s8 a, s8 b) {{ return a; }}\n"])
    read = rng.choice([f"{helper}(*src)", f"{helper}(*src)", f"{helper}(*src)", "*src", "*src", f"{helper}( *src )", f"{helper}(*src + 1)", f"{helper}(g(*src))", "*src++", "src[1]", f"{t} + 1", f"{helper}({helper}(*src))"])
    tail = rng.choice([f"if ({t} == 0) {{\n        }} else {{\n            {c} = {t};\n            continue;\n        }}\n        break;", f"if ({t} == 0) {{\n        }} else {{\n            {c} = {t};\n            continue;\n        }}\n        break;",
                       f"if ({t} == 0) {{}} else {{ {c} = {t}; continue; }}\n        break;",
                       f"if ({t} != 0) {{\n            {c} = {t};\n            continue;\n        }}\n        break;",
                       f"if ({t}) {{\n            {c} = {t};\n            continue;\n        }}\n        break;",
                       f"if ({t} == 0) {{\n        }} else {{\n            {n} = {t};\n            continue;\n        }}\n        break;"])
    mid = rng.choice(["dst += 1;\n        n += 1;", "dst += 1;\n        n += 1;", "dst += 1;", "dst += 1;", "dst += 1;", "", f"use({t});", f"{c} = 1;", "n += 1; k += 2;"])
    after = rng.choice([f"Q({n});", f"Q({n});", f"Q({n});", f"Q({n});", f"Q({n});", f"Q({c});", f"Q({t});", "", f"Q({n}, {t});"])
    outer = rng.choice([("for (;;) {", "}"), ("for (;;) {", "}"), ("for (;;) {", "}"), ("while (1) {", "}"), ("while (1) {", "}"), ("do {", "} while (1);"), ("{", "}"), ("if (n) {", "}")])
    src = (f"{inline}void f(u8 *src, s8 *dst) {{\n    s8 {c};\n    s8 {t};\n    s32 {n};\n    {n} = 0;\n    {c} = *src;\n    {outer[0]}\n"
           f"        *dst = {c};\n        {t} = {read};\n        {mid}\n        {tail}\n    {outer[1]}\n    {after}\n}}\n")
    if rng.random() < .06:
        src = jcommon.mutate(rng, src, [("s8 ", ["s16 ", "s8  "]), ("*src", ["*(src)"])], .3)
    if rng.random() < .04:
        src = common.c_text(rng, 4) + src
    return [src, rng.choice(["f"] * 12 + ["h"])]


FUNCTIONS = {"loop_carried_temp_copy.variants": case}
