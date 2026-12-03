"""Generators for symbol_alias_array (tests/module_diff.py): functions that keep `T *q = &D_x;` beside `extern T D_x;`."""
from .common import mutate


def args(rng):
    sym = rng.choice(["D_800A1000", "D_800A1004", "sTable"])
    ty = rng.choice(["u8", "u8", "s32", "u16"])
    loc = rng.choice(["q", "p", "base"])
    pre = f"extern {ty} {sym};\n" if rng.random() < .9 else ""
    if rng.random() < .15:
        pre += rng.choice([f"extern {ty} other;\n", f"{ty} {sym}_x;\n", f"void use({ty} *);\n", f"extern {ty} {sym};\n"])
    uses = []
    for _ in range(rng.randint(1, 5)):
        uses.append("    " + rng.choice([
            f"x = {loc}[0];", f"x = {loc}[-1];", f"x = *({loc} + 0xDE);", f"y = {loc} + 4;", f"if ({loc}[2] == 1) {{ x = 2; }}",
            f"x = {sym};", f"{loc} = &{sym}[1];", f"{loc}++;", f"{loc} += 1;", f"use(&{sym});", f"x = {loc}.f;", f"x = a->{loc};",
            f"z = &{loc};", f"x == {loc};", f"s32 {loc}2 = 3;"]))
    alias = f"    {ty} *{loc} = &{sym};\n" if rng.random() < .93 else f"    {ty} *{loc};\n"
    if rng.random() < .1:
        alias = f"    {rng.choice(['s16', 'u32'])} *{loc} = &{sym};\n"
    body = alias + "\n".join(uses) + "\n"
    if rng.random() < .2:
        body = "    s32 x;\n    s32 y;\n" + body
    tail = ""
    if rng.random() < .15:
        tail = rng.choice([f"\nvoid g(void) {{ x = {sym}; }}\n", "\nvoid g(void) { }\n"])
    src = pre + f"void f(s32 a)\n{{\n{body}}}\n" + tail
    src = mutate(rng, src, [("{", "{ /* c */"), (";\n", "; /* t */\n"), ("void f", "static void f")], (0, 0, 0, 1))
    return [src, rng.choice(["f"] * 12 + ["g", "h"])]


FUNCTIONS = {"symbol_alias_array.variants": args}
