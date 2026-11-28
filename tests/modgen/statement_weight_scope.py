"""Generators for statement_weight_scope: macro invocations and local stores on their own lines inside loops."""


def stmt(rng, macros):
    return rng.choice([
        f"        {rng.choice(macros + ['OTHER'])}(sz, n2);",
        "        o->cur[j].v[1] = y;",
        "        p->x += y;",
        "        a[i] = b;",
        "        q = y;",
        "        s.t |= z;",
        "        if (c) w = 1;",
        "        y = y + 1;",
        "        else a.b = y;",
        "        o.f = if;",
        "\t\tBITS(sz,\n n2);",
        "        use(sz);",
    ])


def loop(rng, macros):
    kind = rng.choice(["for (j = 0; j < n; j++) {", "while (n--) {", "do {", "while (n) {"])
    body = "\n".join(stmt(rng, macros) for _ in range(rng.randint(1, 4)))
    if rng.random() < .15:
        body = "        do {\n            BITS(a, b);\n        } while (0);\n" + body
    end = "    }" if kind != "do {" else "    } while (n);"
    if rng.random() < .1:
        end = "    } while (0);"
    return f"    {kind}\n{body}\n{end}"


def source(rng):
    macros = ["BITS", "GET"]
    head = rng.choice(["#define BITS(a, b) (a = b)\n", "#define GET(x) x\n#define BITS(a, b) (a = b)\n", "", "# define BITS (a)\n"])
    parts = [loop(rng, macros) for _ in range(rng.randint(1, 3))]
    if rng.random() < .3:
        parts.insert(0, "    BITS(a, b);\n    p->k = y;")
    return f"{head}void f(int n, int y, T *p, int z) {{\n    int j, sz, n2, c, w;\n" + "\n".join(parts) + "\n}\n"


def args(rng):
    header = rng.choice(["", "", "#define OTHER(a, b) 1\n", "#define GET(x) (x)\n"])
    return [source(rng), rng.choice(["f"] * 9 + ["z"]), header]


FUNCTIONS = {"statement_weight_scope.variants": args}
