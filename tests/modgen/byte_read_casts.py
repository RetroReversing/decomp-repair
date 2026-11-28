"""Generators for byte_read_casts: `v = p->f;` with a wide local v, `f` a byte member declared in header or source, and later reads/writes of v."""

READS = ["a = {v} * 3;", "if (top - {v} > 0) {{ b = {v}; }}", "x = top + {v} * lim;", "foo({v});", "z = {v} == 3;", "w = {v};", "r->{v} = 1;", "y = s.{v};"]
WRITES = ["{v}++;", "{v} += 2;", "{v} = 7;", "q = &{v};", "{v} <= 4;"]


def args(rng):
    v = rng.choice(["v", "t", "scale"])
    ty = rng.choice(["s32"] * 3 + ["u32", "int", "unsigned", "unsigned int", "signed", "u8", "s16"])
    decl = rng.choice([f"{ty} {v};", f"{ty} k, {v};", f"{ty} {v}, k2;", f"{ty} {v}, w;"]) if rng.random() < .95 else ""
    uses = [rng.choice(READS if rng.random() < .93 else WRITES).format(v=v) for _ in range(rng.randint(0, 6))]
    body = [f"{v} = p->f;" if rng.random() < .95 else f"{v} = p.f;"]
    if rng.random() < .1:
        body.append(f"{v} = p->f;")
    body += uses
    if rng.random() < .08:
        body.insert(0, "volatile int zz;")
    ind = "\n    "
    src = f"void f(Rec *p) {{\n    {decl}{ind}{rng.choice(['', 's32 k;'])}{ind}{ind.join(body)}\n}}\n"
    fld = "f" if rng.random() < .93 else "g"
    types = rng.choice(["u8", "unsigned char", "s8", "u16"]) if rng.random() < .1 else rng.choice(["u8", "unsigned char"])
    header = rng.choice([f"typedef struct {{ s32 a; {types} {fld}; }} Rec;\n", f"typedef struct {{ s32 a; {types} {fld}, h; }} Rec;\n"])
    where = rng.random()
    if where < .5:
        return [header + src, "f", ""]
    if where < .9:
        return [src, rng.choice(["f"] * 12 + ["g"]), header]
    return [src, "f", ""]


FUNCTIONS = {"byte_read_casts.variants": args}
