"""Generators for mask_helper_return_width (tests/module_diff.py): inline `& 0xFFFF` helpers returning a byte, varied."""
from . import common


def helper(rng):
    head = rng.choice(["inline static", "static inline", "inline", "static", "inline  static"])
    ret = rng.choice(["unsigned char", "signed char", "char", "u8", "s8", "unsigned char", "u16", "unsigned short"])
    arg_t = rng.choice(["u16", "s16", "unsigned short", "short", "s32", "u32", "int", "unsigned", "unsigned int", "u8"])
    mask = rng.choice(["0xFFFF", "0xFFFF", "0xffff", "0XFFFF", "65535", "0xFFFFu", "65535U", "0xFF", "0xFFF"])
    n = rng.choice(["low", "lo16", "mask_it"])
    a = rng.choice(["arg0", "x", "v"])
    body = rng.choice([f"return {a} & {mask};"] * 6 + [f"return {a}&{mask};", f"return {mask} & {a};", f"return {a} & {mask} & 1;", f"return b & {mask};"])
    gap = rng.choice(["\n", " ", "\n  "])
    return f"{head} {ret} {n}({arg_t} {a}){gap}{{\n  {body}\n}}\n"


def variants(rng):
    parts = [helper(rng) for _ in range(rng.randint(0, 3))]
    if rng.random() < .3:
        parts.append(common.c_text(rng, 6))
    rng.shuffle(parts)
    src = "\n".join(parts) + "\ns32 scale(s32 v)\n{\n  return low(v) * 0x18;\n}\n"
    if rng.random() < .1:
        src = src.replace("return", "/* return */ return", 1)
    return [src, "scale", rng.choice(["", "#define x 1"])]


FUNCTIONS = {"mask_helper_return_width.variants": variants}
