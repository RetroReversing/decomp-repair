"""Generators for inline_param_byte_copy (tests/module_diff.py): static inline functions that mask a parameter with 0xFF in both if/else arms."""
from . import common


def variants(rng):
    var = rng.choice(["a", "idx", "v", "slot_in"])
    other = rng.choice(["b", "n"])
    kind = rng.choice(["u8", "u16", "s16", "u32", "s32", "int", "u8", "f32"])
    mask = rng.choice(["0xFF"] * 4 + ["0xff", "0XFF", "0xFFFF", "0xFFx"])
    arm1 = f"{rng.choice(['x', 'tbl'])}[{var} & {mask}] = 1;"
    arm2 = f"{rng.choice(['y', 'tbl'])}[{var} & {mask}] = 2;" if rng.random() < .85 else "y = 0;"
    pre = rng.choice(["", "", "", "", "", f"    q = {var} & {mask};\n", f"    q = {var} & {mask};\n    r = {var} & {mask};\n", f"    s = x.{var} & {mask};\n"])
    cond = rng.choice([f"{other} > 0"] * 5 + [f"{var} & {mask}", f"f({other})"])
    post = rng.choice(["", "", "", f"    z = {var} & {mask};\n"])
    head = rng.choice(["static inline", "inline static", "static   inline", "static inline", "static"])
    ws = rng.choice(["{\n", "\n{\n", "{ "])
    fn = f"{head} void helper({kind} {var}, int {other}) {ws}"
    body = f"{pre}    if ({cond}) {{\n        {arm1}\n    }} else {{\n        {arm2}\n    }}\n{post}"
    if rng.random() < .1:
        body += "    int slot;\n"
    src = fn + body + "}\n\nvoid f(void) {\n    helper(1, 2);\n}\n"
    if rng.random() < .2:
        src += fn.replace("helper", "other_inline") + body + "}\n"
    if rng.random() < .2:
        src = common.c_text(rng, 3) + "\n" + src
    return [src, rng.choice(["f"] * 8 + ["helper"]), ""]


FUNCTIONS = {"inline_param_byte_copy.variants": variants}
