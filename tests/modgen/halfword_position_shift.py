"""Generators for halfword_position_shift (tests/module_diff.py): sprite-drawer loops over u16 counters with positions."""
from .common import mutate


def args(rng):
    t = rng.choice(["u16", "u16", "s16", "unsigned short", "short"])
    wide = rng.choice(["s32", "s32", "int", "u32", "unsigned int"])
    decls = rng.choice([f"{t} i, j; {wide} tx, ty, ly;", f"{t} i, j;\n    {wide} tx;\n    {wide} ty;\n    {wide} ly;",
                        f"{t} i; {t} j; {wide} tx; {wide} ty, ly;"])
    xrhs = rng.choice(["r->cw * i + r->x + X", "r->x + r->cw * i", "i * w + X", "r->cw*i + X"])
    yrhs = rng.choice(["r->y + r->ch * j", "j * h + Y0", "r->y + r->ch * j + 3"])
    lrhs = rng.choice(["ty + Y", "ty", "tx + ty"])
    call = rng.choice(["rect((s16) (tx * 4), ly * 4, 8, 8);", "rect((s16)(tx * 8), (ly) * 4);", "rect(tx * 2, (tx + 1) * 16, ly * 4);",
                       "rect(foo(tx) * 4, ly * 3);", "rect(tx*4, tx * 4 + 1);"])
    loop = rng.choice(["for (i = 0; i < 4; i++) {", "for (i = 0; i < n; i += 1) {", "{"])
    loop2 = rng.choice(["for (j = 0; j < 4; j++) {", "for (j = 0; j < 2; j++) {", "{"])
    src = (f"void draw(R *r, int n) {{\n    {decls}\n    {loop}\n        {loop2}\n        tx = {xrhs};\n        ty = {yrhs};\n"
           f"        ly = {lrhs};\n        {call}\n    }}\n    }}\n}}\n")
    src = mutate(rng, src, [("tx = ", "tx = (s16)"), ("goto", "goto"), ("ly = ty + Y;", "ly = ty / 2;"), ("for (j", "for (k"),
                            ("r->y", "g(r)"), ("ty;", "ty; asm(\"\");"), ("ly * 4", "ly * 4 + 1")])
    return [src, rng.choice(["draw"] * 9 + ["other"])]


FUNCTIONS = {"halfword_position_shift.variants": args}
