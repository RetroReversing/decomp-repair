"""Generators for float_temp_chain_fold: the module's own interpolation loop, mutated so each decline and the fold fire."""
from .common import mutate, test_constants

SOURCE = test_constants("float_temp_chain_fold")["SOURCE"]

EDITS = [("po += 0xC;\n", "po += 0xC;\n        t = x0;\n"), ("        pb += 0xC;\n", ""), ("(po) + 8)) = x0", "(pa) + 8)) = x0"),
         ("        i += 2;\n", "        i += 2;\n        use(i);\n"), ("        x0 *= t;\n", ""), ("        x1 *= t;\n", "        x1 /= t;\n"),
         ("x0 -= y0;", "x0 = y0;"), ("x1 *= t;", "x1 += y1 * t;"), ("    f32 y1;\n", "    float y1;\n"), ("f32 x0;", "f32 x0, z;"),
         ("        x0 += y0;\n", ""), ("i += 2;", "i *= 2;"), ("pb += 0xC;", "pb = pb + 0xC;"), ("(f32) (x1 + y1)", "x1"),
         ("x0 = (*(const f32 *)((char *)(pb) + 8));", "x0 = (*(const f32 *)((char *)(pb) + 8)); x0 = x0;"),
         ("        i += 2;\n", "        i += 2;\n        if (i) { }\n"), ("loop: {", "loop: {\n        z1 = 0;"), ("f32 t,", "f32 t,"),
         ("x1 = ((*(const f32 *)((char *)(pb) + 0xC))) - y1;", "x1 = ((*(const f32 *)((char *)(pb) + 0xC)));"),
         ("po += 0xC;\n    }", "po += 0xC;\n    }\n    y0 = 1;"), ("(po) + 8)) = x0;", "(po) + 8)) = x0 - 1.0f;"),
         ("        x0 -= y0;\n", "        x0 -= y0;\n        pa += 4;\n")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2, 3)), rng.choice(["lerp"] * 8 + ["g"])]


FUNCTIONS = {"float_temp_chain_fold.variants": args}
