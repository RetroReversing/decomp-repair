"""Generators for dividend_in_place (tests/module_diff.py): `V = (X) % K;` and inline `(a - b) / K`."""


def args(rng):
    k = rng.choice(["5", "10", "0x10", "3u", "010", "7L"])
    op = rng.choice(["%", "/", "%", "%="])
    inner = rng.choice(["a - b", "a + b", "x->v - 1", "M2C_FIELD(p, s32 *, 0x10) - c", "f(a) - 1", "a", "a - 1.0", "u + 1", "a - b - c", "(a) + 1"])
    stmt = rng.choice([
        f"n = ({inner}) {op} {k};",
        f"x = 2 * (({inner}) {op} {k}) + 1;",
        f"if ((({inner}) {op} {k}) == 0) {{ y = 1; }}",
        f"n = g(({inner}) {op} {k});",
        f"return ({inner}) {op} {k};",
        f"n = ({inner}) {op} {k} + 2;",
    ])
    stores = [rng.choice(["p->a = 1;", "q.b = 2;", "M2C_FIELD(p, s32 *, 0x10) = 0;", "M2C_FIELD(p, s32 *, 0x14) = 4;", "z = 3;", "p->v = 7;", "M2C_FIELD(p, s32 *, 010) = 1;"])
              for _ in range(rng.randint(0, 3))]
    decls = [d for d in ["    s32 n;", "    u32 u;", "    s32 x;", "    s32 y;"] if rng.random() < .8]
    src = "int f(s32 a, s32 b) {\n" + "\n".join(decls) + "\n" + "\n".join("    " + s for s in stores) + "\n    " + stmt + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"dividend_in_place.variants": args}
