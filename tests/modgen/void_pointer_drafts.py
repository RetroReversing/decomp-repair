"""Generator for void_pointer_drafts.rewrite (tests/module_diff.py): m2c drafts with void pointer parameters and locals."""
from . import common, jcommon

NAMES = ["base", "first", "second", "slots", "typed", "p", "arg0", "temp_v0"]


def draft(rng):
    base, first, second, slots, typed = rng.sample(NAMES, 5)
    quals = ["const void", "void", "volatile void", "const volatile void", "void"]
    head = rng.choice([f"void f({rng.choice(quals)} *{base}, int *{typed}, void **{slots}) {{", f"s32 f({rng.choice(quals)}*{base}) {{",
                       f"void f(void *{base}, const void * {first}) {{", f"void f(int {base}) {{", f"void f({rng.choice(quals)} *{base}, void *{slots}){{"])
    locals_ = [f"    {rng.choice(quals)} *{first};", f"    {rng.choice(quals)} * {second};", f"    {rng.choice(quals)} *{first}; "]
    offs = ["8", "0x278", "4", "0x10", "0X8", "12U", "1L", "0xFFu", "010"]
    body = [rng.choice([f"    {first} = {base} + {rng.choice(offs)};", f"    {second} = {first} - {rng.choice(offs)};",
                        f"    *{slots} = {second} + {rng.choice(offs)};", f"    {first} += {rng.choice(offs)};", f"    {second} -= {rng.choice(offs)};",
                        f"    {typed} = {typed} + 8;", f"    {slots} = {slots} + 8;", f"    {first} += {second};", f"    /* {second} = {first} + 8; */",
                        f"    x = 1;", f"    {first} = {base}+{rng.choice(offs)};", f"\t{second}\t=\t{first}\t-\t8;", f"    {first} = {base};"])
            for _ in range(rng.randint(0, 6))]
    lines = [head]
    if rng.random() < .8:
        lines += rng.sample(locals_, rng.randint(0, 2))
    if rng.random() < .1:
        lines.append("    if (x) {")
        lines += rng.sample(locals_, 1)
        lines.append("    }")
    lines += body
    if rng.random() < .93:
        lines.append("}")
    return "\n".join(lines) + "\n"


def rewrite(rng):
    src = draft(rng)
    if rng.random() < .1:
        src = jcommon.mutate(rng, src, [("void", ["u8", "void"]), ("f(", ["g("])])
    if rng.random() < .1:
        src = common.c_text(rng, 5) + src
    return [src, rng.choice(["f"] * 9 + ["other"])]


FUNCTIONS = {"void_pointer_drafts.rewrite": rewrite}
