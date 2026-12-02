"""Generators for float_role_twins (tests/module_diff.py): the setup routine of tests/test_float_role_twins.py, mutated (single-position
locals, assigned or address-taken locals, a twin literal for the toggles, other callees, keyword and cast contexts) so each family fires."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

SOURCE = test_constants("float_role_twins")["SOURCE"]
EDITS = [("place(obj, cx, cy, 320.0f, 240.0f, 0.0f, 0.0f);", "place(obj, 1.0f, cy, 320.0f, 240.0f, 0.0f, 0.0f);"), ("cx + cx", "1.0f"),
         ("place(table[0], half, cy, cx,", "place(table[0], half, cy, 1.0f,"), ("half = cx * 0.5f;", "half = 1.0f;"),
         ("    half = cx * 0.5f;", "    cx = 80.0f;\n    half = cx * 0.5f;"), ("    half = cx * 0.5f;", "    keep(&cx);\n    half = cx * 0.5f;"),
         ("f32 cx = 160.0f;\n", "f32 cx = 160.0f;\n    f32 cz = 160.0f;\n"), ("f32 cy = 120.0f;\n", "f32 cy = 120.0f;\n    float cw = 120.0f;\n"),
         ("place(obj, cx,", "other(obj, cx,"), ("place(table[i], cx,", "if (place(table[i], cx,"), ("cx + cx", "(f32) (cx + cx)"), ("cy + cy", "cy * cy"),
         ("half = cx * 0.5f;", "half = cx++;"), ("f32 half;", "f32 half = 2.0f;"), ("160.0f", "160"), ("120.0f", ".5f"), ("120.0f;", "1.5e3f;"),
         ("    f32 cy = 120.0f;\n", "    f32 cy = 120.0f; f32 cq = 3.0f;\n"), ("for (i = 0; i < n; i++) {", "for (i = 0; i < n; i++) { f(cx); "),
         ("0.0f, 0.0f);\n    }", "0.0f, 0.0f); g(cy, cy);\n    }"), ("place(table[0], half, cy, cx,", "place(table[0], half, cy, (cx),"),
         ("/* c */", ""), ("  ", " "), ("    s32 i;\n", "    s32 i;\n    f32 cx2 = 160.0f;\n    f32 cy2 = 120.0f;\n"), ("cy + cy", "cy2 + cy2")]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["setup"] * 25 + ["nope"])]


FUNCTIONS = {"float_role_twins.variants": args}
