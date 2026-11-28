"""Generators for float_clamp_reads (tests/module_diff.py): min clamps of field reads and in-place products stored at once."""
from .wave3_m_common import func

READS = ["D_80001000", "rec->x", "p->y", "((Foo *) (((char *) q) + 0x40))->vel", "D_80002000", "lowercase", "G"]
LOC = ["t", "v", "temp_f0", "w"]


def _read(rng):
    return rng.choice(READS)


def variants(rng):
    decls, lines = [], []
    for _ in range(rng.randint(1, 3)):
        k = rng.random()
        t = rng.choice(LOC)
        if k < .4:
            a, b = _read(rng), _read(rng)
            sp = rng.choice(["", " "])
            lines.append(f"    {t} = {a};\n    if ({t} < {b}){rng.choice([chr(10) + '    ', ' '])}{{ {b} = {t}; }}\n")
            if rng.random() < .9:
                decls.append(f"    {rng.choice(['f32', 'float', 'f32', 's32'])} {t};\n")
            if rng.random() < .12:
                lines.append(f"    {t} = 0;\n")
        elif k < .8:
            x, f = _read(rng), _read(rng)
            lines.append(f"    {t} = {x} * {t};\n    {f} = {t};\n")
            lines.append(rng.choice(["", f"    foo({t});\n", f"    g = {t} + 1;\n", f"    {t} = 2.0f;\n", f"    {t} == 1;\n", "    }\n", "    {\n"]))
            if rng.random() < .9:
                decls.append(f"    {rng.choice(['f32', 'float'])} {t};\n")
            if rng.random() < .1:
                decls.append("    f32 product;\n")
        else:
            lines.append(rng.choice(["    foo();\n", "    x = 1;\n"]))
    body = "".join(decls) + "".join(lines)
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, body), name]


FUNCTIONS = {"float_clamp_reads.variants": variants}
