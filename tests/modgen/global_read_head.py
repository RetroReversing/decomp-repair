"""Generators for global_read_head (tests/module_diff.py): `serial = sSerial + 1;` below a run of stores through a parameter."""
from . import statement_slide

STORES = ["M2C_FIELD(p, u8 *, 0x10) = 0;", "M2C_FIELD(p, u16 *, 0x12) = 1;", "M2C_FIELD(p, s32 *, 0x20) = 5;", "x = 1;", "y = 2;", "M2C_FIELD(p, u8 *, 0x30) = 7;",
          "phase = 1.5f;", "p[3] = 1;", "f(x);", "M2C_FIELD(p, s32 *, 0x40) = serial;", "sSerial = 4;", "q->a = 1;"]
READS = ["serial = sSerial + 1;", "serial = sSerial;", "serial = sSerial + 1;", "serial = sSerial + 1;", "serial = gA * gB;", "serial = gA * gB;", "serial = gA * gB;", "serial = x + 1;", "serial = arg + sSerial;", "serial = *gP;", "serial = D_80001000 << 2;",
         "serial = f(x);", "serial = sTbl[1];", "serial = (s32) sSerial;", "serial == sSerial;", "serial = s32 + 1;", "serial = NULL;", "other = sSerial + 1;"]


def source(rng, name):
    n = rng.randint(5, 11)
    stmts = [rng.choice(STORES[:6] if rng.random() < .85 else STORES) for _ in range(n)]
    stmts.insert(rng.randint(3, n), rng.choice(READS))
    if rng.random() < .3:
        stmts.insert(rng.randint(3, len(stmts)), rng.choice(READS))
    decls = "".join(f"    {t} {v};\n" for t, v in [("s32", "x"), ("s32", "y"), ("s32", "serial"), ("s32", "other"), ("f32", "phase")] if rng.random() < .9)
    if rng.random() < .15:
        decls += "    s32 *wp = &x;\n"
    sep = rng.choice(["\n    ", "\n    ", "\n    if (a) {\n    }\n    "])
    return f"void {name}(u8 *p, s32 a, s32 arg) {{\n{decls}    " + sep.join(["\n    ".join(stmts[:rng.randint(0, len(stmts))])]) + "\n    " + "\n    ".join(stmts[len(stmts):]) + "\n}\n"


def source2(rng, name):
    n = rng.randint(5, 11)
    stmts = [rng.choice(STORES[:6] if rng.random() < .85 else STORES) for _ in range(n)]
    stmts.insert(rng.randint(5, n), rng.choice(READS))
    decls = "".join(f"    {t} {v};\n" for t, v in [("s32", "x"), ("s32", "y"), ("s32", "serial"), ("s32", "other"), ("f32", "phase")] if rng.random() < .9)
    return f"void {name}(u8 *p, s32 a, s32 arg) {{\n{decls}    " + "\n    ".join(stmts) + "\n}\n"


def args(rng):
    src = rng.choice([source2, source2, source2, source])(rng, "f")
    if rng.random() < .25:
        src = src.replace("M2C_FIELD(p, u8 *, 0x10) = 0;", "((Emitter *) p)->kind = 0;", 1).replace("u8 *p", "Emitter *p", 1)
    return [src, rng.choice(["f"] * 19 + ["g"]), rng.choice(["", statement_slide.HEADER])]


FUNCTIONS = {"global_read_head.variants": args}
