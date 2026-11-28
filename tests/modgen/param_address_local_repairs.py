"""Generators for param_address_local_repairs: a parameter assigned the address of a local array."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    arr = rng.choice(["sp18", "buf"])
    body = ["    %s %s[%s];" % (rng.choice(["s32", "u8", "Vec3f"]), arr, rng.choice(["4", "", "0x10"]))]
    if rng.random() < .3:
        body.append("    s32 other[2];")
    body += noise(rng, rng.randint(0, 1))
    val = rng.choice(["", "&", "&"]) + rng.choice([arr, arr, "other", "zz"])
    p = rng.choice(["arg0", "arg0", "arg1", "q"])
    asn = "%s = %s;" % (p, val)
    shape = rng.random()
    if shape < .5:
        body.append("    do { %s } while (0);" % asn if rng.random() < .5 else "    do {\n        %s\n    } while (0);" % asn)
    else:
        body.append("    " + asn)
    for _ in range(rng.randint(0, 3)):
        c = rng.random()
        if c < .4:
            body.append("    rotate(sp28, %s);" % p)
        elif c < .55:
            body.append("    %s = 4;" % p)
        elif c < .65:
            body.append("    %s += 4;" % p)
        elif c < .7:
            body.append("    use(%s_addr);" % p)
        elif c < .8:
            body.append("    x = %s.v + %s;" % (p, p))
        else:
            body += noise(rng, 1)
    args = rng.choice(["s32 arg0, s32 arg1", "void *arg0", "s32 arg0", "void", "s32 arg0 , s32 arg1 "])
    return [wrap(rng, NAME, "\n".join(body), args=args), NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"param_address_local_repairs.variants": make}
