"""Generators for integer_lifetime_repairs (tests/module_diff.py): C functions with integer, float and pointer locals reused
across phases, a reassigned parameter, a masked signed phase beside an unsigned local, a one-use flag before a loop counter,
loops and gotos (which make the textual shortcuts decline), plus a header with macros.

`phase_lifetime_repairs`'s generators import `function` from here."""
import re

NAME = "f"
TYPES = ["s32", "s32", "u32", "int", "unsigned int", "signed int", "s32", "u32"]
STEMS = ["phase", "value", "tmp", "i", "flag", "color", "earlier"]
SINKS = ["sink", "use", "put", "emit"]
CALLS = ["get()", "read(1)", "src + 1", "other", "0", "3", "arg + 2", "input"]


def pick(rng, items):
    return rng.choice(items)


class Env:
    def __init__(self, rng):
        self.rng = rng
        count = rng.randint(2, 6)
        self.vars = []
        used = set()
        for _ in range(count):
            stem = pick(rng, STEMS)
            name = stem if stem not in used and rng.random() < .6 else f"{stem}_{rng.randint(1, 3)}"
            if name in used:
                continue
            used.add(name)
            self.vars.append((pick(rng, TYPES), name))
        if rng.random() < .25:
            self.vars.append((pick(rng, ["f32", "float", "f64", "double"]), pick(rng, ["fx", "fy", "fx_1"])))
        if rng.random() < .25:
            self.vars.append((pick(rng, ["u8 *", "s32 *", "void *", "struct Foo *", "Foo *"]), pick(rng, ["cur", "cursor_1", "p"])))
        self.params = pick(rng, ["void", "s32 arg", "s32 input, u32 color", "s32 argument", "u32 input, s32 n", "s32 argument, u32 flags"])
        self.labels = ["out", "again"]

    def v(self):
        return pick(self.rng, self.vars)[1]

    def names_of(self, kind):
        if kind == "num":
            return [n for t, n in self.vars if not t.endswith("*") and "f" not in t[:1]]
        return [n for _, n in self.vars]

    def decls(self):
        out = []
        for t, n in self.vars:
            out.append(f"    {t}{'' if t.endswith('*') else ' '}{n};")
        if self.rng.random() < .1 and len(self.vars) > 1:
            out.append("    s32 extra, second;")
        return out


def stmt(env, depth, in_loop):
    rng = env.rng
    v = env.v
    r = rng.random()
    if depth > 2:
        r *= .6
    if r < .22:
        return f"{v()} = {pick(rng, CALLS)};"
    if r < .3:
        return f"{v()} = {v()};"
    if r < .4:
        return f"{pick(rng, SINKS)}({v()});"
    if r < .45:
        return f"{pick(rng, SINKS)}(({v()} & {pick(rng, ['0xff', '255', '0xFF', '0x1f'])}) << {rng.randint(1, 16)});"
    if r < .48:
        return f"{pick(rng, SINKS)}((int)({v()} & 0xff));"
    if r < .52:
        return f"{v()} = {v()} + {rng.randint(1, 4)};"
    if r < .55:
        return f"{v()}++;"
    if r < .57:
        return f"{pick(rng, SINKS)}(&{v()});"
    if r < .59:
        return f"{v()}.x = {v()};"
    if r < .61:
        return pick(rng, [f"goto {pick(rng, env.labels)};", f"{pick(rng, env.labels)}:", "return;", "return 0;", "break;" if in_loop else "step();"])
    if r < .75:
        s = f"if ({v()}{pick(rng, ['', ' > 0', ' == 1', ' && ' + v()])}) {{\n" + block(env, depth + 1, in_loop, rng.randint(1, 3)) + "    }"
        if rng.random() < .3:
            s += " else {\n" + block(env, depth + 1, in_loop, rng.randint(1, 2)) + "    }"
        return s
    if r < .83:
        return f"while ({v()}) {{\n" + block(env, depth + 1, True, rng.randint(1, 3)) + "    }"
    if r < .9:
        i = v()
        return f"for ({i} = 0; {i} < {pick(rng, ['n', v(), '8'])}; {i}++) {{\n" + block(env, depth + 1, True, rng.randint(1, 2)) + "    }"
    if r < .93:
        return "do {\n" + block(env, depth + 1, True, 2) + f"    }} while ({v()});"
    return f"{v()} = {pick(rng, ['a', 'b'])}({v()});"


def block(env, depth, in_loop, count):
    return "".join("    " * (depth + 1) + stmt(env, depth, in_loop) + "\n" for _ in range(count))


def phases(env):
    """One local assigned, used, reassigned and used again: the shape the splits and merges look for."""
    rng = env.rng
    lines = []
    for _ in range(rng.randint(2, 4)):
        x = pick(rng, env.names_of("num") or [env.v()])
        lines.append(f"    {x} = {pick(rng, CALLS)};")
        for _ in range(rng.randint(1, 3)):
            lines.append("    " + pick(rng, [f"{pick(rng, SINKS)}({x});", f"{pick(rng, SINKS)}(({x} & 0xff) << 8);", f"y = {x} + 1;"]))
        if rng.random() < .25:
            lines.append("    " + stmt(env, 1, False).replace("\n", "\n"))
    return lines


def parameter_mode(rng):
    p = pick(rng, ["argument", "arg", "input"])
    t = pick(rng, ["s32", "u32", "int", "u8", "unsigned int"])
    lines = [f"void {NAME}({t} {p}) {{", "    s32 value;"]
    for _ in range(rng.randint(0, 2)):
        lines.append(f"    call({p}{pick(rng, [' & 0xff', '', ' + 1'])});")
    lines.append(pick(rng, ["    if (!ready) {\n        call(" + p + " & 0xff);\n    }", "    use(" + p + ");"]))
    lines.append(pick(rng, [f"    {p} = source_value;", f"    {p} = {p} + source_value;", f"    if (ready) {p} = source_value;",
                            f"    {p} = source_value;\n    call({p});", f"    while (ready) {p} = source_value;", f"    {p} = f({p});"]))
    lines.append(f"    value = {p};")
    for _ in range(rng.randint(0, 2)):
        lines.append("    " + pick(rng, ["sink(value);", f"sink({p});", "step();", f"x = &{p};", f"{p}++;"]))
    lines.append("}")
    return "\n".join(lines) + "\n"


def masked_mode(rng):
    mask = pick(rng, ["0xff", "0xFF", "255", "0x1f"])
    read = pick(rng, [f"sink((phase & {mask}) << 16);", f"sink(phase & {mask});", f"sink(((phase & {mask})));", "sink(phase);", f"sink(x + (phase & {mask}));"])
    first = pick(rng, ["earlier = input;\n    sink(earlier);", "earlier = input;", "{ u32 earlier; earlier = input; sink(earlier); }"])
    assign = pick(rng, ["phase = color;", "phase = color;", "if (input) { phase = color; }", "phase = 3;", "phase = color;\n    sink(earlier);"])
    tail = pick(rng, ["phase = input;\n    if (phase < 0) sink(0);", "", "phase = input;"])
    decls = "    u32 earlier;\n    s32 phase;\n" if first[0] != "{" or rng.random() < .5 else "    s32 phase;\n"
    return f"unsigned {NAME}(unsigned input, unsigned color) {{\n{decls}    {first}\n    {assign}\n    {read}\n    {tail}\n    return 0;\n}}\n"


def counter_mode(rng):
    flag = pick(rng, ["flag", "mode", "first"])
    counter = pick(rng, ["i", "idx"])
    t = pick(rng, ["s32", "u32", "int"])
    t2 = t if rng.random() < .85 else pick(rng, ["s32", "u32"])
    pre = pick(rng, [f"{flag} = read(0);", f"{flag} = read(0);\n    if ({flag}) go();", f"{flag} = a;\n    {flag} = b;", ""])
    loop = pick(rng, [f"for ({counter} = 0; {counter} < n; {counter}++) {{\n        work({counter});\n    }}",
                      f"{counter} = 0;\n    while ({counter} < n) {{\n        work({counter});\n        {counter}++;\n    }}",
                      f"for ({counter} = n; {counter}; {counter}--) {{\n        work(1);\n    }}",
                      f"{counter} = 0;\n    do {{\n        work({counter});\n    }} while ({counter}++ < n);"])
    post = pick(rng, ["", f"use({flag});", "goto out;\n    out:\n    done();", ""])
    return f"void {NAME}(s32 n) {{\n    {t} {flag};\n    {t2} {counter};\n    {pre}\n    {loop}\n    {post}\n}}\n"


def function(rng):
    r = rng.random()
    if r < .12:
        return parameter_mode(rng)
    if r < .24:
        return masked_mode(rng)
    if r < .36:
        return counter_mode(rng)
    env = Env(rng)
    lines = [f"void {NAME}({env.params}) {{"] + env.decls()
    if rng.random() < .7:
        lines += phases(env)
    lines += [block(env, 0, False, 1).rstrip("\n") for _ in range(rng.randint(1, 5))]
    if rng.random() < .5:
        lines += phases(env)
    lines.append("}")
    return "\n".join(lines) + "\n"


HEADERS = ["", "", "", "", "#define call(x) #x\n", "#define sink(x) put(x)\n", "#define K 1\n", "int ready;\n", "#define value tmp\n", "#define LOG(x) use(x)\n"]


def args(rng):
    src = function(rng)
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    return [src, NAME if rng.random() < .97 else "g", pick(rng, HEADERS)]


def args2(rng):
    return args(rng)[:2]


def _loop_ranges(source, name):
    from decomprepair import integer_lifetime_repairs as m
    from decomprepair.integer_repair_support import view
    part = view(source, name)
    return None if part is None else m.loop_ranges(part)


def _jump_crosses(source, name, start, end):
    from decomprepair import integer_lifetime_repairs as m
    from decomprepair.integer_repair_support import view
    part = view(source, name)
    return None if part is None else m.jump_crosses(part, start, end)


def jump_args(rng):
    a = args2(rng)
    n = len(a[0])
    return a + [rng.randint(0, n), rng.randint(0, n)]


def depth_args(rng):
    src = function(rng)
    return [src, rng.randint(0, len(src) + 3)]


FUNCTIONS = {
    "integer_lifetime_repairs.variants": args,
    "integer_lifetime_repairs.parameter_split_variants": args,
    "integer_lifetime_repairs.counter_reuse_variants": args2,
    "integer_lifetime_repairs.masked_phase_reuse": args2,
    "integer_lifetime_repairs.depth": depth_args,
    "integer_lifetime_repairs.loop_ranges": args2,
    "integer_lifetime_repairs.jump_crosses": jump_args,
}
WRAPPERS = {"integer_lifetime_repairs.loop_ranges": _loop_ranges, "integer_lifetime_repairs.jump_crosses": _jump_crosses}
