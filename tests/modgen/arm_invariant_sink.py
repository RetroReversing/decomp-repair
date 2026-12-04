"""Generators for arm_invariant_sink: the module's allocator shape (a value used by one arm of an if) with spoilers."""
from . import common


def variants(rng):
    expr = rng.choice(["~mask", "mask + 1", "size * 8", "mask | 3", "gAlign[tag]", "*p", "f(mask)", "size - mask", "mask++", "-size"])
    init = rng.random() < .6
    decl = f"    s32 inverse = {expr};\n" if init else f"    s32 inverse;\n    inverse = {expr};\n"
    then_use = rng.choice(["", "inverse"]) if rng.random() < .3 else ""
    else_use = rng.choice(["(old + mask) & inverse", "old + inverse", "inverse", "old"])
    then_body = f"        u32 old = gTop;\n        u32 end = old - size{' + ' + then_use if then_use else ''};\n        gTop = end;\n        return end;\n"
    else_body = f"        u32 old = gBottom;\n        u32 start = {else_use};\n        gBottom = start + size;\n        return start;\n"
    after = rng.choice(["", "", "    mask = 0;\n", "    use(inverse);\n"])
    shape = rng.random()
    if shape < .75:
        branch = f"    if (tag == 45) {{\n{then_body}    }} else {{\n{else_body}    }}\n"
    elif shape < .9:
        branch = f"    if (tag == 45) {{\n{else_body}    }}\n"
    else:
        branch = f"    if (tag == 45)\n        return 0;\n    else {{\n{else_body}    }}\n"
    mid = rng.choice(["", "    size = size + 1;\n", "    mask = size;\n", "    tag++;\n"])
    text = f"s32 pick(s32 size, s32 tag, s32 *p)\n{{\n    s32 mask = gAlign[tag] - 1;\n{decl}{mid}{branch}{after}}}\n"
    if rng.random() < .05:
        text += common.c_text(rng, 4)
    return [text, rng.choice(["pick"] * 15 + ["gone"])]


FUNCTIONS = {"arm_invariant_sink.variants": variants}
