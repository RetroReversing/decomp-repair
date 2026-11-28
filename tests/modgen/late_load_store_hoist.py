"""Generators for late_load_store_hoist: a record initialised by constant stores, then a store of a loaded value (direct or staged)."""
from . import common


def const_store(rng, p):
    lhs = rng.choice([f"{p}->f{rng.randrange(0x80):x}", f"{p}->type", f"{p}->a75", f"(*(s32 *)((char *)({p}) + 0x{rng.randrange(0x80):x}))",
                      f"M2C_FIELD({p}, s16 *, 0x{rng.randrange(0x40):x})", f"*({p} + 4)", f"g_{rng.randrange(4)}"])
    val = rng.choice(["0", "1", "0x3F2", "-1", "1.0f", "(s32) 0x40", "(u8)3", "0x40U", "2.5", "x", "foo()"])
    return f"    {lhs} = {val};"


def generate(rng):
    p, e = rng.choice([("c", "e"), ("rec", "src")])
    lines = [const_store(rng, p) for _ in range(rng.randint(1, 8))]
    mode = rng.random()
    if mode < .45:
        tail = [rng.choice([f"    {p}->serial = {e}->serial + 0x21;", f"    {p}->serial = M2C_FIELD({e}, s32 *, 0x6C);", f"    {p}->f80 = {e}->v;", f"    {p}->n = k;",
                            f"    {p}->serial = f({e}->v);", f"    {p}->z = {e}->v * 2;", f"    {p}->serial += {e}->v;", f"    {p}->x = {e}->x; {p}->y = {e}->y;"])]
    elif mode < .85:
        tail = [f"    t = (void *) (*(u16 *)((char *){e} + 0x6A)); sum = (u32) t + 0x21;", f"    (*(s16 *)((char *)({p}) + 0x6A)) = (s16) sum;"]
        if rng.random() < .3:
            tail = [f"    t = {e}->v;", f"    sum = t + 1;", f"    {p}->w = sum;"]
        if rng.random() < .2:
            tail = [f"    u = {e}->q;"] + tail
    else:
        tail = [common.c_text(rng, 4), f"    {p}->serial = {e}->serial + 0x21;"]
    if rng.random() < .3:
        lines.insert(rng.randrange(len(lines) + 1), "    " + rng.choice(["#ifdef X", "/* c */", "", "if (k) {", "}"]))
    src = f"void f(Rec *{e}, Rec *{p})\n{{\n    s32 sum;\n    void *t;\n" + "\n".join(lines + tail) + "\n    done();\n}\n"
    return [src, rng.choice(["f"] * 9 + ["h"])]


FUNCTIONS = {"late_load_store_hoist.variants": generate}
