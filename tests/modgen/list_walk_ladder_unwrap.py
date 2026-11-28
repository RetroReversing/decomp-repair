"""Generators for list_walk_ladder_unwrap: the m2c break/fence ladder around a linked-list find, with perturbations."""
import random

NAMES = ["f", "func_80001234", "lookup"]


def source(rng, name):
    nil = rng.choice(["NULL", "NULL", "0"])
    v, r = rng.choice([("p", "r"), ("temp_a1", "temp_v0"), ("cur", "res")])
    fence = rng.choice([
        f"{{ void *__fence_{v}; __fence_{v} = {v}; {r} = __fence_{v}; }}\n            __repair_entry_{v} = {v};\n            ",
        f"__repair_entry_{v} = {v};\n            ",
        "", "x = 1;\n            ",
        f"if ({v}) {{ __fence_x = 1; }}\n            ",
        f"__fence_{v} = {v};\n            "])
    test = rng.choice([f"{v}->key != arg0", f"KEY({v}) != arg0", f"({v}->key) != arg0", f"{v}->key != arg0 && 1", f"{v}->key == arg0", f"*({v} + 4) != arg0", f"f({v}, 2) != g(1)"])
    brk = rng.choice(["break;", "{ break; }", "{\n                break;\n            }"])
    nxt = rng.choice([f"{v}->next", f"NEXT({v})", f"*({v} + 8)"])
    decls = rng.choice([f"    void *{v};\n    void *{r};\n", f"    Node *{v};\n    int {r};\n", f"    void *{r};\n    void *{v};\n", "", f"    s32 *{v};\n    void *{r};\n    void *__repair_entry_{v};\n"])
    ladder = (f"\n{decls}\n    {v} = {rng.choice(['head', 'arg1->first', 'g_list'])};\n    if ({v} != {nil}) {{\n        {r} = {nil};\n        do {{\n            {fence}if (!({test})) {brk}\n"
              f"            {v} = {nxt};\n            {r} = {nil};\n        }} while ({v} != {nil});\n    }}\n    return {r};\n")
    return f"void *{name}(s32 arg0) {{{ladder}}}\n"


def args(rng):
    name = rng.choice(NAMES)
    src = source(rng, name if rng.random() < .95 else "other")
    if rng.random() < .1:
        src = src.replace("return", "retur", 1) if rng.random() < .5 else src.replace("    }\n    return", "    }\n    x = 2;\n    return", 1)
    return [src, name]


FUNCTIONS = {"list_walk_ladder_unwrap.variants": args}
