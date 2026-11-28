"""Generators for member_update_reread (tests/module_diff.py)."""
from . import common

NAMES = ["update", "func_80004000", "tick"]


def source(rng, name):
    if rng.random() < 0.06:
        return common.c_text(rng, 20)
    if rng.random() < 0.06:
        return f'INCLUDE_ASM("asm/nonmatchings/foo", {name});\n'
    pre = "void before(void *self) {\n    temp->x += 1;\n}\n" if rng.random() < 0.25 else ""
    local = rng.choice(["temp_a1", "temp_v0", "self"])
    load_kind = rng.choice(["m2c", "arrow"])
    load_expr = "M2C_FIELD(self, Part **, 0x48)" if load_kind == "m2c" else "self->part"
    base_mut = rng.choice(["", "", "", "    self++;\n", "    self = 0;\n"])
    local_mut = rng.choice(["", "", "", f"    {local}++;\n", f"    {local} %= 2;\n", f"    {local} = 0;\n"])
    early_upd = f"    {local}->angle += 1;\n" if rng.random() < 0.2 else ""
    n_updates = rng.choice([1, 2, 4, 8])
    upds = []
    for _ in range(n_updates):
        op = rng.choice(["+", "-", "&", "|", "^"])
        val = rng.choice(["0x100", "-0x10", "4", "-4"])
        place_kind = rng.choice(["m2c", "arrow"])
        place = f"M2C_FIELD({local}, s32 *, 0x1C)" if place_kind == "m2c" else f"{local}->angle"
        cast = "(s32) " if rng.random() < 0.5 else ""
        if rng.random() < 0.5:
            rhs_place = place if rng.random() < 0.85 else f"{local}->other"
            upds.append(f"        {place} = {cast}({rhs_place} {op} {val});")
        else:
            upds.append(f"        {place} {op}= {val};")
    return (f"{pre}/* é */\nvoid {name}(void *self) {{\n    Part *{local};\n"
            f"{early_upd}{base_mut}{local_mut}"
            f"    {local} = {load_expr};\n"
            f"    if ({local} != 0) {{\n" + "\n".join(upds) + "\n    }\n}\n")


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"member_update_reread.variants": args}
