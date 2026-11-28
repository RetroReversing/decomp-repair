"""Generators for callback_call_through_field (tests/module_diff.py): `M2C_FIELD(p, void **, 0x10) = cb; cb(args);` and asm with jalr."""
from . import common

TYPES = ["void **", "M2C_UNK **", "s32 (**)(s32, s32)", "void (**)(void *)", "u8 *", "s32 ( ** ) ( )"]
CBS = ["cb", "func_80001000", "handler", "fn2"]


def variants(rng):
    lines = ["void f(void *a0) {"]
    used = []
    for _ in range(rng.randint(1, 3)):
        cb = rng.choice(CBS)
        used.append(cb)
        p = rng.choice(["a0", "arg0->x", "(*a0)", "foo(a0)", "a0[1]", "a0->b->c", "a0 + 1"])
        lead = rng.choice(["    ", "\t", ""])
        ref = rng.choice(["", "&", "& "])
        lines.append(f"{lead}M2C_FIELD({p}, {rng.choice(TYPES)}, {rng.choice(['0x10', '8', '0xFF'])}) = {ref}{cb};")
        gap = rng.choice(["", "", "  "])
        args = rng.choice(["", "a0", " a0, 1 ", "a0->y"])
        lines.append(f"{lead}{cb if rng.random() < .9 else 'other'}({args});{gap}")
        if rng.random() < .3:
            lines.append(common.c_text(rng, 3))
    lines.append("}")
    asm = ""
    if rng.random() < .85:
        asm = "jalr $t9\nnop\n"
        for cb in used:
            if rng.random() < .25:
                asm += f"jal {cb}\n"
    return ["\n".join(lines) + "\n", rng.choice(["f"] * 9 + ["g"]), asm]


FUNCTIONS = {"callback_call_through_field.variants": variants}
