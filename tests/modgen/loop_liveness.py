"""Generators for loop_liveness (tests/module_diff.py): locals declared and reset around braced loops (do/while, for, while),
with a use chosen as the `last` reference; WRAPPERS builds the real `part`, `decl` and `last` the callers pass."""
import re

from . import common

NAMES = ["i", "n", "t", "acc", "v0"]


def loop(rng, var, depth=0):
    ind = "    " * (depth + 1)
    kind = rng.choice(["do", "for", "while", "do"])
    inner = []
    for _ in range(rng.randint(1, 4)):
        inner.append(ind + "    " + rng.choice([
            f"{var} = 0;", f"{var} = 1;", f"{var} = {var} + 1;", f"{var} += 2;", f"f({var});", f"x = {var};", "x++;",
            f"{var} = foo({var});", "y = z;", f"if (c) {{ {var} = 0; }}", f"{var} = 0 ;", "break;", "g();", f"lab: {var} = 3;",
        ]))
    if depth < 1 and rng.random() < .35:
        inner.insert(rng.randint(0, len(inner)), loop(rng, var, depth + 1))
    body = "\n".join(inner)
    head = {"do": "do {", "for": f"for (k = 0; k < {rng.choice(['n', var, '4'])}; k++) {{",
            "while": f"while ({rng.choice(['x', var, 'c < 3'])}) {{"}[kind]
    tail = f"{ind}}} while ({rng.choice(['x', var, 'c < 3', 'n'])});" if kind == "do" else f"{ind}}}"
    return f"{ind}{head}\n{body}\n{tail}"


def source(rng):
    var = rng.choice(NAMES)
    init = rng.choice(["", "", " = 0", " = 5", " = x + 1"])
    parts = [f"    s32 {var}{init};", "    s32 x;", "    s32 k;"]
    for _ in range(rng.randint(1, 3)):
        parts.append(rng.choice([loop(rng, var), loop(rng, var), f"    {var} = 4;", f"    f({var});", "    y = 0;",
                                 f"    {var} = {var} + 1;", "    goto out;" if rng.random() < .1 else "    h();"]))
    return var, "void func_80001000(int c) {\n" + "\n".join(parts) + "\n}\n"


def args(rng):
    from decomprepair.integer_repair_support import view
    for _ in range(50):
        var, src = source(rng)
        part = view(src, "func_80001000")
        decl = re.search(rf"(?:s32)\s+(?P<name>{var})\s*(?:=\s*(?P<value>[^;]+))?;", part.clean)
        uses = [m for m in re.finditer(rf"\b{var}\b", part.clean) if m.start() > decl.end()]
        if not uses:
            continue
        last = rng.choice(uses[-3:] + uses[:1])
        return [src, "func_80001000", *decl.span("name"), decl.start(), decl.end(), decl["value"] is not None, last.start()]
    return [common.c_text(rng, 8), "func_80001000", 0, 0, 0, 0, False, 0]


class _Fake:
    def __init__(self, clean, ns, ne, start, end, has_value):
        self.fields = {"name": clean[ns:ne], "value": "1" if has_value else None, "type": "s32"}
        self.s, self.e = start, end

    def __getitem__(self, key):
        return self.fields[key]

    def start(self):
        return self.s

    def end(self):
        return self.e


def python(source, name, ns, ne, start, end, has_value, last):
    from decomprepair import loop_liveness
    from decomprepair.integer_repair_support import view
    part = view(source, name)
    if part is None:
        return NotImplemented
    return loop_liveness.final_reuse(part, _Fake(part.clean, ns, ne, start, end, has_value), _Fake(part.clean, 0, 0, last, last, 0))


FUNCTIONS = {"loop_liveness.final_reuse": args}
WRAPPERS = {"loop_liveness.final_reuse": python}
