"""Generators for late_store_increment (tests/module_diff.py): `t = F + K; ... F = t;` in m2c's M2C_FIELD layout."""
from .common import mutate

F = "M2C_FIELD(self, {}, {})"
MIDS = ["shade = ~(phase >> 0xC);", "M2C_FIELD(self, s8 *, 0x73) = shade;", "M2C_FIELD(self, s8 *, 0x72) = shade;",
        "shade = M2C_FIELD(self, s32 *, 0x34);", "other(self);", "M2C_FIELD(self, s8 *, 0x35) = shade;",
        "shade = M2C_FIELD(peer, s32 *, 0x34);", "shade = 3;", "self->count = 1;", "shade = *(s32 *)self;"]


def args(rng):
    sums = [("timer", "0x34", "+ 1"), ("phase", "0x3C", "+ 0x123")]
    if rng.random() < .3:
        sums[1] = ("phase", "0x3C", "- 4")
    if rng.random() < .3:
        sums = sums[:1]
    lines = []
    for local, off, step in sums:
        lines.append(f"{local} = {F.format('s32 *', off)} {step};")
    for local, off, step in sums:
        if rng.random() < .15:
            continue
        lines.insert(rng.randint(len(sums), len(lines)), f"{F.format('s32 *', off)} = {local};")
    for _ in range(rng.randint(0, 4)):
        lines.insert(rng.randint(1, len(lines)), rng.choice(MIDS))
    lines.append(f"height = {F.format('u16 *', '0x3A')} + (timer >> 2);")
    lines.append(f"{F.format('s16 *', '0x6A')} = height;")
    cond = rng.choice([f"({F.format('s32 *', '0x38')} + 0x14) < (height & 0xFFFF)", "height < 3", "(u16)height > 2",
                       "timer > 1", "phase > 2"])
    lines.append(f"if ({cond}) {{\n        done({rng.choice(['self', 'self', 'timer'])});\n    }}")
    decls = ["s16 height;", "s32 phase;", "s32 timer;", "s8 shade;"]
    if rng.random() < .1:
        decls.pop(rng.randrange(len(decls)))
    if rng.random() < .1:
        decls = ["u32 phase;", "s32 timer;", "s16 height;", "s8 shade;"]
    src = "void tick(void *self)\n{\n" + "".join(f"    {d}\n" for d in decls) + "\n" + "".join(f"    {l}\n" for l in lines) + "}\n"
    src = mutate(rng, src, [("s32 timer;", "volatile s32 timer;"), ("0x3C", "0x35"), ("+ 1;", "+ 1;\n    other(self);")], rounds=(0, 0, 0, 0, 1))
    return [src, rng.choice(["tick"] * 30 + ["nope"])]


FUNCTIONS = {"late_store_increment.variants": args}
