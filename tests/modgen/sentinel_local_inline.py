"""Generators for sentinel_local_inline (tests/module_diff.py): constant locals feeding compares."""
from .wave3_m_common import func

TYPES = ["s32", "u32", "int", "register s32", "unsigned int", "short", "unsigned", "signed int", "float", "u8"]


def variants(rng):
    lines = []
    for local in rng.sample(["sentinel", "none", "k", "lim"], rng.randint(1, 3)):
        t = rng.choice(TYPES)
        val = rng.choice(["-1", "0", "0x7F", "-0x10", "255U", "3", "- 1"])
        style = rng.random()
        if style < .6:
            lines.append(f"{t} {local} = {val};")
        else:
            lines.append(f"{t} {local};")
            lines.append(rng.choice([f"{local} = {val};", f"x = y;\n    {local} = {val};", f"if (c) {local} = {val};", f"{local} = {val}; {local} = 2;"]))
        for _ in range(rng.randint(0, 3)):
            lines.append(rng.choice([f"if (hit != {local}) {{ y(); }}", f"if ({local} == hit) y();", f"r = hit == {local};", f"if ({local} == {local}) z();",
                                     f"r = {local};", f"{local}++;", f"{local} = hit;", f"q = &{local};", f"r = o->{local};", f"if (hit < {local}) y();",
                                     f"return {local} != 0;", f"{local}\n    != hit;"]))
        if rng.random() < .15:
            lines.append(f"{local} = {val};")
    body = "\n    ".join(lines)
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "none"]


FUNCTIONS = {"sentinel_local_inline.variants": variants}
