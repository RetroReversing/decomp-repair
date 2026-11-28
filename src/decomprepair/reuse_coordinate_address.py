"""Reuse a dead 32-bit scalar for a real staged coordinate address.

A MIPS O1 call already stages two addresses and reads both. Reusing a dead
scalar as the first address, then casting it back for its original halfword
read, reduced a linked diagnostic by five points per site. The integer pointer
cast and one-shot scope are matching scaffolding; the scalar supplies the real
address. This is offered only for the 32-bit MIPS integer and pointer ABI.
"""
import itertools
import re

from . import integer_abi
from .csource import _blank
from .integer_repair_support import IDENT, edit, view
from .paired_coordinate_address import _definitions
from .pattern_repairs import close
from .pointer_pair_repairs import qualified_types
from .reuse_measured_index import _dead_after, _inside_loop

FAMILY = 'reuse_coordinate_address'


def _after_resets(text, start, finish, name, macros):
    """Ignore only complete, pure assignment/read pairs that reset this local."""
    later = text[start:finish]
    reset = re.compile(rf'\(\s*{re.escape(name)}\s*=\s*({IDENT})\s*\.\s*({IDENT})\s*,\s*{re.escape(name)}\s*\)')
    for m in reversed(list(reset.finditer(later))):
        macro = macros.get(m[1])
        if not macro or macro[0] is not None or re.search(rf'\b{re.escape(name)}\b', macro[1]):
            return None
        later = later[:m.start()] + ' ' * (m.end() - m.start()) + later[m.end():]
    return text[:start] + later + text[finish:]


def variants(source, name, header='', flags=None):
    flags = flags.split() if isinstance(flags, str) else list(flags or ())
    if '-mgp32' not in flags or any(x.startswith(('-D', '-include', '-imacros', '-Wp,', '-Xpreprocessor', '@', '-mgp64'))
                                    or (x.startswith('-mabi') and x not in ('-mabi=32', '-mabi=o32')) for x in flags):
        return []
    clean = _blank(source)
    context = clean + '\n' + _blank(header)
    if (re.search(r'(?m)^\s*#\s*(?:include|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__|goto|setjmp|longjmp)\b', clean)
            or re.search(r'(?m)^\s*#\s*(?:include|import)\b', _blank(header))
            or {'s32', 'u32', 'u16'} & qualified_types(context)
            or any(integer_abi.scalar(t, context, 'mips') != v for t, v in (('s32', (32, True)), ('u32', (32, False)), ('u16', (16, False))))):
        return []
    part = view(source, name)
    if not part:
        return []
    macros = _definitions(context)
    if {'s32', 'u32', 'u16'} & macros.keys():
        return []
    active = clean[clean.rfind('}', 0, part.opening) + 1:part.end]
    names = []
    for decl in re.finditer(r'\bs32\s+(' + IDENT + r')\s*;', clean[part.opening + 1:part.end]):
        before = clean[part.opening + 1:part.opening + 1 + decl.start()]
        n = decl[1]
        shadows = re.findall(rf'\b{IDENT}\s+\**\s*{re.escape(n)}\s*(?=[;=,\[)])', active)
        if before.count('{') == before.count('}') and len(shadows) == 1 and n not in macros:
            names.append(n)
    pattern = re.compile(
        r'\{\s*u32\s+(?P<off>__repair_coord_offset(?P<suf>_\d+|))\s*,\s*'
        r'(?P<base>__repair_coord_base(?P=suf))\s*;\s*(?P<decl>u16\s*\*\s*'
        r'(?P<x>__repair_coord_x(?P=suf))\s*,\s*\*\s*(?P<y>__repair_coord_y(?P=suf))\s*;)')
    edits_by_name = {}
    for m in pattern.finditer(clean, part.opening, part.end):
        if _inside_loop(clean, part.opening, m.start()):
            continue
        end = close(clean, m.start(), '{', '}')
        if not end:
            continue
        body = clean[m.start():end]
        order = (f'do {{ {m["y"]} = (u16 *)({m["base"]} + {m["off"]}); }} while (0); '
                 f'{m["x"]} = (u16 *)({m["off"]} + {m["base"]});')
        at = body.find(order)
        if at < 0 or len(re.findall(rf'\b{re.escape(m["x"])}\b', body)) != 3:
            continue
        use = re.search(rf'\*\s*{re.escape(m["x"])}\b', body[at + len(order):])
        if not use:
            continue
        for n in names:
            if re.search(rf'\b{re.escape(n)}\b', body):
                continue
            masked = _after_resets(clean, end, part.end, n, macros)
            if masked is None or not _dead_after(masked, end, part.end, n, macros):
                continue
            order_at = m.start() + at
            use_at = order_at + len(order) + use.start()
            new = (f'do {{ {n} = (s32)({m["off"]} + {m["base"]}); }} while (0); '
                   f'{m["y"]} = (u16 *)({m["base"]} + {m["off"]});')
            edits_by_name.setdefault(n, []).append([
                (m.start('decl'), m.end('decl'), f'u16 *{m["y"]};'),
                (order_at, order_at + len(order), new),
                (use_at, use_at + len(use[0]), f'*(u16 *){n}'),
            ])
            break
    out = []
    for edits in edits_by_name.values():
        # Individual alternatives plus pairs avoid hiding a two-site improvement.
        for count in (1, 2):
            for group in itertools.combinations(edits[:3], count):
                out.append((FAMILY, edit(source, [item for section in group for item in section])))
    return out[:6]


REPAIR = {'families': (FAMILY,), 'variants': variants, 'needs': ('source', 'name', 'header', 'flags'),
          'archs': ('mips',)}
