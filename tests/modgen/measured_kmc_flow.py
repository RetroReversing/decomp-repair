"""Generators for measured_kmc_flow: the (source, rows) pairs the module's own tests pass to `variants` (recorded by running
those tests with a recording wrapper), lightly mutated (source tokens, row text and marks), so every helper's real branches
fire in the differential test. Each private helper is also diffed alone, fed the recorded cases that make it answer."""
import copy
import importlib.util
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / "src"))
from decomprepair import measured_kmc_flow as M  # noqa: E402


def _record():
    """Every `variants(...)` call the two test files make, deep-copied at call time."""
    seen = []
    for name in ("test_measured_kmc_flow.py", "test_reversed_repeated_product.py"):
        spec = importlib.util.spec_from_file_location("_kmc_cases_" + name[:-3], ROOT / "tests" / name)
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        real = mod.variants

        def recorder(*args, _real=real):
            seen.append(copy.deepcopy(args))
            return _real(*args)

        mod.variants = recorder
        for attr in sorted(dir(mod)):
            if attr.startswith("test_"):
                try:
                    getattr(mod, attr)()
                except Exception:
                    pass
    return [(s, n, h, [tuple(r) for r in rows]) for s, n, h, rows in seen]


POOL = _record()
WITH_HEADER = ("_early_float_load", "_byte_guard_return", "_in_place_float_ranges", "_float_sum_destination",
               "_packed_color_channels", "_scaled_field_store", "_volatile_table_base", "_nonnull_call_result",
               "_initial_record_pointer", "_shade_clamp_storage", "_unsigned_table_guard", "_byte_pair_scan",
               "_stage_volatile_float_pair", "_parameter_store_widths", "_capture_loop_float_before_setup",
               "_reversed_repeated_product", "_collapse_identical_assignments")
NO_HEADER = ("_guarded_constant_stores", "_float_scale_carrier", "_byte_subtraction_carrier", "_inline_interpolated_product",
             "_link_pointer_reload", "_stage_record_float_reset", "_delay_stack_formal_copy", "_split_saved_flag_mask")


def _call(fn, case):
    source, name, header, rows = case
    try:
        if fn.__name__ in WITH_HEADER:
            return fn(source, name, header, rows)
        if fn.__name__ in NO_HEADER:
            return fn(source, name, rows)
        return fn(source, name, header, rows)
    except Exception:
        return None


FIRING = {}
for _n in WITH_HEADER + NO_HEADER + ("variants",):
    _fn = getattr(M, _n)
    FIRING[_n] = [c for c in POOL if _call(_fn, c)]

NUMS = re.compile(r"\b\d+\b")
WORDS = re.compile(r"\b[A-Za-z_]\w*\b")
SWAPS = [("$v0", "$v1"), ("$a0", "$a1"), ("$s0", "$s1"), ("$f0", "$f2"), ("$f12", "$f14"), ("lw ", "lh "), ("sw ", "sh "), ("addiu", "addu")]


def _mutate_source(rng, s):
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        kind = rng.randrange(6)
        if kind == 0:
            hits = list(NUMS.finditer(s))
            if hits:
                m = rng.choice(hits)
                s = s[:m.start()] + str(rng.choice((0, 1, 2, 4, 8, 12, 24, 40, 100, int(m.group()) + 1))) + s[m.end():]
        elif kind == 1:
            hits = list(WORDS.finditer(s))
            if len(hits) > 2:
                a, b = rng.sample(hits, 2)
                s = s.replace(a.group(), b.group(), 1)
        elif kind == 2:
            lines = s.split("\n")
            if len(lines) > 2:
                i = rng.randrange(len(lines))
                lines[i] = lines[i] + rng.choice((" // c", " /* c */", ""))
                s = "\n".join(lines)
        elif kind == 3:
            lines = s.split("\n")
            if len(lines) > 3:
                del lines[rng.randrange(1, len(lines) - 1)]
                s = "\n".join(lines)
        elif kind == 4:
            s = s.replace("    ", "  ", 1) if rng.random() < .5 else s.replace("\n", "\n\n", 1)
        else:
            s = s + rng.choice(("\n", "", "\nint x;\n"))
    return s


def _mutate_rows(rng, rows):
    rows = list(rows)
    for _ in range(rng.choice((0, 0, 0, 1, 1, 2))):
        if not rows:
            break
        kind = rng.randrange(5)
        i = rng.randrange(len(rows))
        mark, left, right = rows[i]
        if kind == 0:
            pair = rng.choice(SWAPS)
            left, right = left.replace(*pair, 1), right
            if rng.random() < .5:
                right = right.replace(*pair, 1)
        elif kind == 1:
            mark = rng.choice((" ", "r", "o", "<", ">"))
        elif kind == 2:
            del rows[i]
            continue
        elif kind == 3:
            rows.insert(i, (" ", "nop", "nop"))
            continue
        else:
            left = NUMS.sub(lambda m: str(int(m.group()) + rng.choice((0, 1, 4))), left, count=1)
        rows[i] = (mark, left, right)
    return rows


def _case(rng, pool_name):
    firing = FIRING.get(pool_name) or POOL
    pool = firing if (firing is POOL or rng.random() < .75) else POOL
    source, name, header, rows = copy.deepcopy(rng.choice(pool))
    if rng.random() < .6:
        source = _mutate_source(rng, source)
    if rng.random() < .5:
        rows = _mutate_rows(rng, rows)
    if rng.random() < .05:
        name = rng.choice(("g", "f2", "main"))
    if rng.random() < .1:
        header = rng.choice(("int x;", "#define foo 1", "extern f32 table[];", "void __repair_loop_float;"))
    return source, name, header, rows


def _generator(fn_name):
    def gen(rng):
        source, name, header, rows = _case(rng, fn_name)
        if fn_name in NO_HEADER:
            return [source, name, rows]
        return [source, name, header, rows]
    return gen


FUNCTIONS = {"measured_kmc_flow." + n: _generator(n) for n in ("variants",) + WITH_HEADER + NO_HEADER}
