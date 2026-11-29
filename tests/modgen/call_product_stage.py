"""Generators for call_product_stage (tests/module_diff.py): fixed-point vector steps with narrow calls, shifted member stores and free locals."""
from . import common


def args(rng):
    proto_ty = rng.choice(["s16", "s16", "s8", "s32", "int"])
    protos = [f"{proto_ty} wave_y(s16);", f"{rng.choice(['s16', 's32'])} wave_x(s16);", "s32 heading(s32);"]
    if rng.random() < .1:
        protos.append("s16 wave_x(s16);")
    words = [w for w in ["len", "dir", "vx", "vy", "tmp"] if rng.random() < .85]
    decls = [f"    s32 {w};" for w in words] + [f"    {rng.choice(['s16', 's32'])} angle;"]
    body = ["    dir = heading(body->x);" if "dir" in words else "    angle = heading(body->x);", "    angle = dir % 0x1000;"]
    outs = []
    for i, (x, f) in enumerate([("vx", "wave_x"), ("len", "wave_y")]):
        by = rng.choice(["speed", "speed", "", "vx"])
        body.append(f"    {x} = {f}(angle){' * ' + by if by else ''};")
        outs.append(x)
    stores = []
    for x in outs:
        k = rng.random()
        if k < .3:
            stores.append(f"    body->{rng.choice(['x', 'y'])} = -({x} >> {rng.choice([12, 8])});")
        elif k < .6:
            stores.append(f"    body->{rng.choice(['x', 'y'])} = {x} >> {rng.choice([12, 16])};")
        elif k < .75:
            stores.append(f"    body->{rng.choice(['z', 'w'])} = -{x};")
        elif k < .85:
            stores.append(f"    body.{rng.choice(['x', 'y'])} = ({x} >> 4);")
        else:
            stores.append(f"    body->z = {x};")
    if rng.random() < .15:
        stores.append("    body->q = len;")
    if rng.random() < .1:
        stores.append(f"    body->r = {rng.choice(['wave_x', 'wave_y'])}(angle);")
    if rng.random() < .15:
        body.insert(0, "    do {")
        stores.append("    } while (0);")
    if rng.random() < .1:
        body.insert(0, "    while (speed) {")
        stores.append("    }")
    src = "\n".join(protos) + "\n\nvoid launch(Body *body, s32 speed) {\n" + "\n".join(decls) + "\n\n" + "\n".join(body) + "\n" + "\n".join(stores) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("s32 vy;", "volatile s32 vy;").replace("s32 tmp;", "volatile s32 tmp;")
    return [src, rng.choice(["launch"] * 24 + ["other"])]


FUNCTIONS = {"call_product_stage.variants": args}
