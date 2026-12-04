"""Generators for member_read_local (tests/module_diff.py): a struct local whose pointer member is read several times in one `if` block."""
from . import wave90a_shapes as w

MEMBERS = [("sp44", "void *"), ("ptr", "u8 *"), ("count", "s32"), ("owner", "struct Foo  *"), ("pp", "s32 **"), ("v", "unsigned  int")]


SAFE = ["{r}.{m}->x == 1", "{r}.{m}->y = 2;", "{r}.{m} != NULL", "x = {r}.{m};", "foo({r}.{m});", "{r}.{m} == 0"]


def reads(rng, rec, mem, n):
    out = []
    for _ in range(n):
        form = rng.choice(SAFE if rng.random() < .85 else ["{r}.{m}->x == 1", "{r}.{m}->y = 2;", "{r}.{m} != NULL", "x = {r}.{m};", "foo({r}.{m});", "{r}.{m}[0] = 1;",
                           "{r}.{m} += 1;", "p = &{r}.{m};", "{r}.{m} = 0;", "q = a.{r}.{m};", "{r}.{m}.z = 1;", "{r}.{m}Extra = 1;", "{r}.{m} == 0"])
        out.append(form.format(r=rec, m=mem))
    return out


def args(rng):
    name = w.pick_name(rng)
    rec = rng.choice(["scratch", "out", "rec"])
    chosen = rng.sample(MEMBERS, rng.randint(1, 3))
    fields = " ".join(f"{t} {m};" for m, t in chosen)
    if rng.random() < .5:
        fields = "s32 a[4]; " + fields
    kw = rng.choice(["struct", "struct", "union", "struct Tag"])
    decls = [f"{kw} {{ {fields} }} {rec};", "s32 x;"]
    if rng.random() < .07:
        decls = [f"{kw} {{ {fields} }}  {rec} ;", "s32 x;"]
    stmts = []
    for _ in range(rng.choice((1, 1, 2))):
        mem = rng.choice(chosen)[0] if rng.random() < .9 else "nothere"
        tests = reads(rng, rec, mem, rng.choice((2, 3, 4, 5, 6)))
        cond = " && ".join(t for t in tests if not t.endswith(";")) or "x != 0"
        inner = [t for t in tests if t.endswith(";")]
        head = rng.choice(["if (" + cond + ")", "if(" + cond + ")", "while (" + cond + ")", "if (" + cond + ")"])
        brace = rng.random() < .93
        stmts += [head] + (["{"] if brace else []) + ["    " + s for s in inner] + (["}"] if brace else [])
        if rng.random() < .3:
            stmts.append(w.noise(rng))
    if rng.random() < .05:
        decls.append(f"s32 {chosen[0][0]}_copy;")
    src = w.func(rng, name, decls, stmts)
    return [src, w.target(rng, name)]


FUNCTIONS = {"member_read_local.variants": args}
