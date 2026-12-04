"""Generators for goto_label_else_arm (tests/module_diff.py): the early-arm-with-goto shape of tests/test_goto_label_else_arm.py, mutated."""
from modgen.common import mutate

SOURCE = """extern s32 hit(f32 *);
extern void push(f32 *);
void f(f32 *p, f32 r, s32 *flag) {
    f32 d;
    f32 v;
    if (r > 0.0f) {
        if ((hit(p) << 0x18) != 0) {
            v = p[0] + r;
            *flag = 1;
            goto join;
        }
        d = p[1] - r;
        if (d < r) {
            push(p);
            v = p[0] + d;
            *flag = 2;
        join:
            p[2] = v;
        }
    }
}
"""
BLOCK = SOURCE.split("    f32 v;\n", 1)[1].rsplit("}\n", 1)[0]
EDITS = [
    ("            p[2] = v;\n        }\n", "            p[2] = v;\n        }\n        r = 0;\n"),
    ("(hit(p) << 0x18) != 0", "hit(p) == 0"), ("(hit(p) << 0x18) != 0", "p != NULL"), ("(hit(p) << 0x18) != 0", "hit(p)"),
    ("join:\n            p[2] = v;", "join: p[2] = v;"), ("join:", "join2:"), ("goto join;", "goto join2;"),
    ("        join:\n", "        join:\n            p[3] = 1;\n"), ("            p[2] = v;\n", "            while (v) { v--; }\n"),
    ("            p[2] = v;\n", "            s32 q;\n"), ("            p[2] = v;\n", ""), ("goto join;", "goto join; goto join;"),
    ("        }\n        d =", "        } else { r = 1; }\n        d ="), ("void f(", "void g("), ("f32 d;\n", "f32 d; f32 e;\n"),
    ("    if (r > 0.0f) {", "    {"), ("            p[2] = v;\n", "            p[2] = v;\n            return;\n"),
    ("            *flag = 1;\n", "            /* goto join; */\n"), ("            *flag = 2;\n", "            *flag = 2; x: y = 1;\n"),
]


def args(rng):
    src = SOURCE
    if rng.random() < .35:
        src = src.replace(BLOCK, BLOCK + BLOCK.replace("join", "join2"), 1)
    src = mutate(rng, src, EDITS, rounds=(0, 1, 1, 2, 3))
    return [src, "f" if rng.random() < .93 else "g"]


FUNCTIONS = {"goto_label_else_arm.variants": args}
