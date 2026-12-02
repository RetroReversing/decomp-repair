"""Generators for join_call_arm_copy: the module's switch-then-shared-call shape with varied arms, joins and spoilers."""
from . import common


def variants(rng):
    arms = ""
    for c in rng.sample([1, 2, 3, 4], rng.randint(1, 3)):
        body = rng.choice([f"id = {c};\n        break;", f"id = {c};\n        if (arg1) {{\n            id = 5;\n        }}\n        break;",
                           f"id = {c};\n        if (arg1) {{\n            goto done;\n        }}\n        break;",
                           f"id = {c};\n        return;", f"id = {c};\n        for (;;) break;\n        break;", f"id = {c};\n        while (arg1) arg1--;\n        break;"])
        arms += f"    case {c}:\n        {body}\n"
    default = rng.choice(["    default:\n        id = 9;\n        break;\n", "    default:\n        id = 9;\n", "", "    default:\n        if (arg1) {\n            id = 7;\n            goto done;\n        }\n        id = 9;\n        break;\n"])
    label = rng.choice(["    done:\n", "    done:\n", ""])
    call = rng.choice([
        "update(play(id, d, 0xFF), table[(u16) idx], obj + 0x24, 0);", "res = play(id, d, 0xFF);", "update(play(id, d, f(1)), 2);",
        "update(play(id, d, 0xFF), 2);", "res = other(id);", "foo(bar(id, 1), baz(2));", "update(id, 3);"])
    ret = rng.choice(["s32 ", "void ", "u8 "])
    text = (f"{ret}play(s32 id, f32 dist, u8 vol);\nvoid update(s32 chan, void *marker);\nextern void *table[];\n\nvoid pick(void *obj, s32 arg1)\n{{\n"
            f"    s16 idx;\n    u16 id;\n    s32 res;\n    f32 d;\n\n    d = nearest(obj, &idx);\n    switch (*(u8 *) obj) {{\n{arms}{default}    }}\n{label}    {call}\n}}\n")
    if rng.random() < .05:
        text += common.c_text(rng, 4)
    return [text, rng.choice(["pick"] * 15 + ["gone"])]


FUNCTIONS = {"join_call_arm_copy.variants": variants}
