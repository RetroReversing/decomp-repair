"""Generators for reload_temp_inline (tests/module_diff.py): m2c-layout functions (one statement per line, braces on their own
lines) whose locals cache plain field reads at the head of a loop and again at its end, with uses in calls, conditions,
loops and conditional blocks, stores that block the inlining, helpers, and one-line packed variants."""
FIELDS = ["p->head", "p->tail", "p->size", "M2C_FIELD(p, s32 *, 0x10)", "q->count", "0x20", "gflag", "p->a.b"]
CALLS = ["step", "func_80001234", "M2C_BITWISE(s32, x)"]


class Gen:
    def __init__(self, rng):
        self.rng = rng
        self.temps = rng.sample(["s1", "v1", "s2", "t0", "a2", "v0"], rng.randint(2, 4))
        self.defs = {}
        for i, t in enumerate(self.temps):
            earlier = self.temps[:i]
            if earlier and rng.random() < .4:
                self.defs[t] = f"{rng.choice(earlier)} {rng.choice(['-', '+', '*'])} {rng.choice(FIELDS)}"
            else:
                self.defs[t] = rng.choice(FIELDS)
        self.lines = []

    def emit(self, text, ind):
        self.lines.append("    " * ind + text)

    def redefine(self, ind):
        for t in self.temps:
            if self.rng.random() < .9:
                self.emit(f"{t} = {self.defs[t]};", ind)

    def use(self):
        rng, t = self.rng, self.rng.choice(self.temps)
        u = rng.choice(self.temps)
        return rng.choice([f"step({t});", f"budget = {t} + {u};", f"x = {t};", f"{rng.choice(CALLS)}({t}, {u});", f"p->head = {t};", f"budget += {t} - 1;",
                           f"{u} = {t} + 1;", f"x = scaled({t});", f"budget = {t};", f"q->count = {t} * 2;", f"step(&{t});", f"{t}++;"])

    def cond(self):
        rng, t = self.rng, self.rng.choice(self.temps)
        u = rng.choice(self.temps)
        return rng.choice([f"{t} < {u}", f"{t} > 0 && budget > 0", f"{t} != 0", f"{u} - {t} < 3", f"step({t})"])

    def block(self, depth, ind):
        rng = self.rng
        for _ in range(rng.randint(1, 3)):
            k = rng.random()
            if k < .55 or depth >= 2:
                self.emit(self.use(), ind)
            elif k < .72:
                self.emit(f"while ({self.cond()})", ind)
                self.emit("{", ind)
                self.block(depth + 1, ind + 1)
                if rng.random() < .85:
                    self.redefine(ind + 1)
                if rng.random() < .1:
                    self.emit("continue;", ind + 1)
                self.emit("}", ind)
            elif k < .8:
                self.emit("do", ind)
                self.emit("{", ind)
                self.block(depth + 1, ind + 1)
                if rng.random() < .85:
                    self.redefine(ind + 1)
                self.emit("}", ind)
                self.emit(f"while ({self.cond()});", ind)
            elif k < .95:
                self.emit(f"if ({self.cond()})", ind)
                self.emit("{", ind)
                self.block(depth + 1, ind + 1)
                if rng.random() < .3:
                    self.redefine(ind + 1)
                self.emit("}", ind)
                if rng.random() < .35:
                    self.emit("else", ind)
                    self.emit("{", ind)
                    self.block(depth + 1, ind + 1)
                    if rng.random() < .3:
                        self.redefine(ind + 1)
                    self.emit("}", ind)
            else:
                self.emit(rng.choice(["p->tail = 1;", "foo();", "goto end;", "x = p->size;"]), ind)


def args(rng):
    g = Gen(rng)
    helper = ""
    if rng.random() < .3:
        helper = rng.choice(["static inline s32 scaled(s32 v) { return v * 4; }\n", "inline s32 scaled(s32 v) { return foo(v); }\n", ""])
    decl = ", ".join(g.temps + ["x"]) if rng.random() < .6 else None
    g.lines.append(f"    s32 {decl};" if decl else "")
    if not decl:
        g.lines.pop()
        for t in g.temps + ["x"]:
            g.lines.append(f"    s32 {t};")
    if rng.random() < .1:
        g.lines.append("    s32 *ptr;")
    g.redefine(1)
    g.block(0, 1)
    body = "\n".join(g.lines)
    params = rng.choice(["struct S *p, struct S *q, s32 budget", "void *p, void *q, s32 budget", "void"])
    if rng.random() < .1:
        body += "\n    /* note */"
    src = f"{helper}void func({params})\n{{\n{body}\n}}\n"
    if rng.random() < .2:   # packed lines
        src = src.replace("\n        ", " ", rng.randint(1, 6))
    if rng.random() < .1:
        src = src.replace("\n    {\n", " {\n", 1)
    return [src, "func" if rng.random() < .96 else "other"]


FUNCTIONS = {"reload_temp_inline.variants": args}
