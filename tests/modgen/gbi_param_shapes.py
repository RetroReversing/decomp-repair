"""Generators for gbi_param_shapes (tests/module_diff.py): m2c drafts that write display-list commands through a cursor passed by
address (tests/test_gbi_param_shapes.py: gaps in the argument words, `(s16)` reads, masked and summed locals, the tile line), their
`gbi_macro_param_cursor` rewrites (for `finish`) and wrapper blocks that split the run."""
from decomprepair.gbi_macro_commands import PARAMETER_FAMILY
from decomprepair.gbi_macro_commands import variants as macro_variants

from .common import mutate

LINE = "((((s32) ((s16) arg3 + 7) >> 3) & 0x1FF) << 9) | 0xF5480000"
COMMAND_POOL = [
    (LINE, "((arg4 & 3) << 0x12) | 0x07000000 | ((arg4 & 0xF) * 0x10)"),
    ("((((s16) arg5 * 4) & 0xFFF) << 0xC) | 0xF4000000", "(((temp_t1 * 4) & 0xFFF) << 0xC) | 0x07000000"),
    ("(((temp_t0 * 4) & 0xFFF) << 0xC) | 0xE4000000", "0"),
    ("0xB4000000", "arg5 << 0x15"),
    ("0xB3000000", "0x04000400"),
    ("0xE7000000", "0"),
    ("0xE6000000", "0"),
    ("0xFB000000", "0xFF80C0FF"),
    ("((((s32) (arg1 << 0x10) >> 0xE) & 0xFFF) << 0xC) | 0xF2000000", "0x000FC03C"),
    ("0xF5000000 | (s16) arg3", "(s32) (arg1 << 0x10) >> 0x10"),
]
VALUE_POOL = ["    temp_t0 = arg1 & 0xFFFF;\n", "    temp_t1 = ((s16) arg5 + (s16) arg3) - 1;\n", "    temp_t1 = temp_t0 + 0xD;\n", "    arg4 = arg4 & 3;\n", "    temp_t0 = arg3 & 0xFF;\n",
              "    temp_t1 = arg1 + arg3;\n"]
PARAMS = ["void **arg0, s32 arg1, s32 arg3, s32 arg4, s32 arg5", "void **arg0, s32 arg1, s32 arg3, s32 arg4, s32 arg5", "void **arg0, s32 arg1", "Gfx **arg0, u32 arg1, s32 arg3",
          "s32 arg0, s32 arg1", "void **arg0, s32 arg2, s32 arg5", "void **arg0"]


def draft(rng):
    commands = [rng.choice(COMMAND_POOL) for _ in range(rng.randint(1, 5))]
    count = len(commands)
    values = "".join(rng.sample(VALUE_POOL, rng.randint(0, 3)))
    declared = "".join(f"    s32 {n};\n" for n in ("temp_t0", "temp_t1") if n in values)
    names = "".join(f"    void *temp_a{k};\n" for k in range(count))
    body = ["    temp_a0 = *arg0;"]
    for k, (first, second) in enumerate(commands):
        if k + 1 < count:
            body.append(f"    temp_a{k + 1} = temp_a{k} + 8;")
        body.append(f"    M2C_FIELD(temp_a{k}, s32 *, 0) = {first};")
        body.append(f"    M2C_FIELD(temp_a{k}, s32 *, 4) = {second};")
    body.append(f"    *arg0 = temp_a{count - 1} + 8;")
    if rng.random() < .2:
        i = rng.randrange(1, len(body))
        j = min(len(body), i + rng.randint(1, 4))
        body = body[:i] + ["    do {"] + body[i:j] + ["    } while (0);"] + body[j:]
    src = f"void draw({rng.choice(PARAMS)}) {{\n{declared}{names}\n{values}" + "\n".join(body) + "\n}\n"
    return mutate(rng, src, [("*arg0 = temp_a", "*arg1 = temp_a"), ("temp_a0 = *arg0;", "temp_a0 = *arg0;\n    arg1 = 5;"), ("s32 temp_t0;", "u32 temp_t0;"), ("void draw", "static void draw"),
                             ("if", "if"), ("temp_a0 = *arg0;", "if (arg1) {\n    temp_a0 = *arg0;\n    }")], rounds=(0, 0, 0, 0, 1))


def pick(rng):
    src = draft(rng)
    if rng.random() < .6:
        found = [t for f, t in macro_variants(src, "draw", "") if f == PARAMETER_FAMILY]
        if found:
            return found[0]
    return src


def variants_args(rng):
    return [draft(rng), "draw" if rng.random() < .96 else "nope", rng.choice(["", "", "typedef struct { s32 w0, w1; } Gfx;"])]


def finish_args(rng):
    return [pick(rng), "draw" if rng.random() < .96 else "nope"]


FUNCTIONS = {"gbi_param_shapes.variants": variants_args, "gbi_param_shapes.finish": finish_args}
