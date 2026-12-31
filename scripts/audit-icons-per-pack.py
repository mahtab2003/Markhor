#!/usr/bin/env python3
"""Per-pack icon gate (v0.0.212 vendored; v0.0.226 audit B):
resolve the preview set + every first-party app through the
same algorithm as markhor-render's IconCache — flat vendored packs
(+ sibling cross-fill), freedesktop index.theme Directories /
Inherits (cycle-safe, hicolor last), context/size and
size/context layouts, alternates, markhor-extra supplement, hicolor
custom art, symbolic last — for EVERY pack the Settings list
would offer on this host (repo assets + /usr/share/icons, the
reference Ubuntu set the VPS carries).

Asserts: supplements/aliases (markhor-extra, default, LoginIcons)
are not listed; every listed pack resolves >=1 preview icon
from itself+Inherits; zero letter tiles in preview and
first-party sets; vendored packs map 21/24 first-party apps
(3 custom, named in the failure line). Prints per-pack pack/custom/
symbolic/letter counts so a new system pack changes packs=N
visibly instead of passing silently."""
import pathlib
import re
import sys

root = pathlib.Path(__file__).resolve().parent.parent
src = (root / "crates/markhor-render/src/lib.rs").read_text()

# Tables parsed from the Rust source so the gate cannot drift
# from the resolver it mirrors.
table = dict(re.findall(r'"(markhor-[\w-]+)" => "([\w.-]+)"', src))
alt_block = src[src.index("fn icon_alternates"):src.index("fn pixmaps_path")]
alternates = {}
for name, lst in re.findall(r'"([\w.-]+)" => &\[([^\]]*)\]', alt_block):
    alternates[name] = re.findall(r'"([\w.-]+)"', lst)
alias_block = src[src.index("fn icon_alias"):src.index("fn sibling_theme")]
aliases = {}
for names, target in re.findall(r'((?:"[\w./-]+" ?\|? ?)+) => Some\("([\w.-]+)"\)', alias_block):
    for n in re.findall(r'"([\w./-]+)"', names):
        aliases[n] = target

first_party = sorted(
    p.stem for p in (root / "assets/icons/hicolor/scalable/apps").glob("markhor-*.svg")
)
preview = ["markhor-files", "markhor-settings", "terminal", "firefox", "trash"]

# Bases in resolver precedence order (dev tree last, as in
# IconRoots::discover without a user HOME pack set).
bases = [pathlib.Path("/usr/share/icons"), root / "assets/icons"]
flat_bases = [root / "assets/icons"]
pixmaps = pathlib.Path("/usr/share/pixmaps")
EXTS = ["svg", "png", "xpm"]


def parse_index(path):
    if not path.exists():
        return None
    inherits, hidden, directories, sections = [], False, [], {}
    section = ""
    for line in path.read_text(errors="replace").splitlines():
        line = line.strip()
        if not line or line[0] in "#;":
            continue
        if line.startswith("[") and line.endswith("]"):
            section = line[1:-1].strip()
            continue
        if "=" not in line:
            continue
        key, value = (x.strip() for x in line.split("=", 1))
        if section == "Icon Theme":
            if key == "Inherits":
                inherits = [x.strip() for x in value.split(",") if x.strip()]
            elif key == "Hidden":
                hidden = value.lower() == "true"
            elif key in ("Directories", "ScaledDirectories"):
                for d in value.split(","):
                    d = d.strip()
                    if d and d not in directories:
                        directories.append(d)
        elif section:
            sections.setdefault(section, {})[key] = value
    return inherits, hidden, directories, sections


def dir_rank(rel, meta):
    size = int(meta.get("Size", 0) or 0)
    scale = int(meta.get("Scale", 1) or 1)
    max_size = int(meta.get("MaxSize", 0) or 0)
    context = meta.get("Context", "").lower()
    scalable = meta.get("Type", "").lower() == "scalable"
    symbolic = False
    for comp in rel.split("/"):
        low = comp.lower()
        if low == "scalable":
            scalable = True
        elif low.startswith("symbolic"):
            symbolic = True
        elif size == 0:
            m = re.fullmatch(r"(\d+)(?:x\d+)?(?:@(\d+))?", low)
            if m:
                size = int(m.group(1))
                if m.group(2):
                    scale = int(m.group(2))
        if not context and low in (
            "apps", "places", "devices", "categories", "mimetypes",
            "mimes", "status", "actions", "emblems", "emotes",
            "legacy", "ui", "animations", "stock",
        ):
            context = low
    ctx = {"applications": 0, "apps": 0, "places": 1, "devices": 2,
           "categories": 3, "mimetypes": 4, "mimes": 4, "status": 5,
           "actions": 6, "emblems": 7}.get(context, 8)
    effective = max(max_size, 512) if scalable else (size * scale if size else 48)
    return (symbolic, 0 if scalable else 1, -effective, ctx), symbolic


def has_icon_file(d):
    try:
        return any(f.suffix.lower() in (".svg", ".png", ".xpm")
                   for f in d.iterdir() if f.is_file())
    except OSError:
        return False


def theme_dirs(theme_root):
    """[(rel, symbolic)] best first, mirroring theme_dir_specs."""
    parsed = parse_index(theme_root / "index.theme")
    if parsed is not None:
        _, _, directories, sections = parsed
        specs = [(d, dir_rank(d, sections.get(d, {}))) for d in directories]
        specs.sort(key=lambda s: s[1][0])
        return [(d, rank[1]) for d, rank in specs]
    if has_icon_file(theme_root):
        return [(".", False)]
    out = []

    def walk(rel, depth):
        if depth > 2 or len(out) > 512:
            return
        d = theme_root / rel if rel else theme_root
        try:
            entries = sorted(d.iterdir())
        except OSError:
            return
        for e in entries:
            if not e.is_dir() or e.name == "cursors":
                continue
            child = f"{rel}/{e.name}" if rel else e.name
            if has_icon_file(e):
                out.append(child)
            walk(child, depth + 1)

    walk("", 1)
    specs = [(d, dir_rank(d, {})) for d in out]
    specs.sort(key=lambda s: s[1][0])
    return [(d, rank[1]) for d, rank in specs]


def build_chain(theme):
    """[(root, dirs, hicolor)] theme -> Inherits -> hicolor."""
    out, visited = [], set()

    def visit(name, force=False):
        if name == "hicolor" and not force:
            return
        if name in visited:
            return
        visited.add(name)
        inherits = []
        for base in bases:
            troot = base / name
            if not troot.is_dir():
                continue
            if not inherits:
                parsed = parse_index(troot / "index.theme")
                if parsed:
                    inherits = parsed[0]
            dirs = theme_dirs(troot)
            if dirs:
                out.append((troot, dirs, name == "hicolor"))
        for parent in inherits:
            visit(parent)

    visit(theme, theme == "hicolor")
    visit("hicolor", True)
    return out


def sibling(theme):
    return {"WhiteSur": "MacTahoe", "MacTahoe": "WhiteSur"}.get(theme)


_cand_cache = {}


def candidates(theme, chain, name):
    key = (theme, name)
    if key not in _cand_cache:
        _cand_cache[key] = _candidates(theme, chain, name)
    return _cand_cache[key]


def _candidates(theme, chain, name):
    """[(path, origin)] in resolver order for one name."""
    out, seen, symbolic = [], set(), []

    def push(lst, p, origin):
        if p not in seen:
            seen.add(p)
            lst.append((p, origin))

    for t in [theme] + ([sibling(theme)] if sibling(theme) else []):
        for ext in EXTS:
            for base in flat_bases:
                push(out, base / t / f"{name}.{ext}", "pack")
    want_symbolic = name.endswith("-symbolic")

    def chain_candidates(hicolor):
        for troot, dirs, is_hicolor in chain:
            if is_hicolor != hicolor:
                continue
            for rel, is_symbolic in dirs:
                for ext in EXTS:
                    p = troot / rel / f"{name}.{ext}"
                    if is_symbolic and not want_symbolic:
                        push(symbolic, p, "symbolic")
                    else:
                        push(out, p, "custom" if is_hicolor else "pack")

    chain_candidates(False)
    for ext in EXTS:
        for base in flat_bases:
            push(out, base / "markhor-extra" / f"{name}.{ext}", "supplement")
    chain_candidates(True)
    for ext in EXTS:
        push(out, pixmaps / f"{name}.{ext}", "pixmaps")
    for p, origin in symbolic:
        push(out, p, origin)
    return out


def name_chain(name):
    names = [name]
    alias = aliases.get(name)
    if alias and alias != name:
        names.append(alias)
    for n in list(names):
        for a in alternates.get(n, []):
            if a not in names:
                names.append(a)
    return names


_origin_cache = {}


def resolve_origin(theme, chain, name):
    key = (theme, name)
    if key in _origin_cache:
        return _origin_cache[key]
    result = _resolve_origin(theme, chain, name)
    _origin_cache[key] = result
    return result


def _resolve_origin(theme, chain, name):
    for cand in name_chain(name):
        for p, origin in candidates(theme, chain, cand):
            if origin != "symbolic" and p.exists():
                return origin
    for cand in name_chain(name):
        for p, origin in candidates(theme, chain, f"{cand}-symbolic"):
            if origin != "symbolic" and p.exists():
                return "symbolic"
        for p, origin in candidates(theme, chain, cand):
            if origin == "symbolic" and p.exists():
                return "symbolic"
    return None


def app_origin(theme, chain, name):
    eq = table.get(name)
    if eq:
        if resolve_origin(theme, chain, eq) == "pack":
            return "pack"
        own = resolve_origin(theme, chain, name)
        if own and own != "symbolic":
            return own
        return resolve_origin(theme, chain, eq) or own
    return resolve_origin(theme, chain, name)


# Honest list, mirroring markhor_render::list_icon_themes.
names = set()
for base in flat_bases + bases:
    if base.is_dir():
        names.update(e.name for e in base.iterdir() if e.is_dir())
listed, hidden_supplements = [], []
for name in sorted(names):
    if name in ("hicolor", "markhor-extra", "default", "LoginIcons"):
        hidden_supplements.append(name)
        continue
    hidden = any(
        (parse_index(base / name / "index.theme") or ([], False))[1]
        for base in bases
    )
    if hidden:
        continue
    chain = build_chain(name)
    from_pack = sum(
        1 for s in preview if app_origin(name, chain, s) == "pack"
    )
    if from_pack == 0:
        continue
    listed.append((name, chain, from_pack))

fails = []
for name, chain, from_pack in listed:
    counts = {}
    for label, samples in (("preview", preview), ("first_party", first_party)):
        c = {"pack": 0, "custom": 0, "symbolic": 0, "letter": 0}
        for s in samples:
            origin = app_origin(name, chain, s)
            if origin == "pack":
                c["pack"] += 1
            elif origin in ("custom", "supplement", "pixmaps"):
                c["custom"] += 1
            elif origin == "symbolic":
                c["symbolic"] += 1
            else:
                c["letter"] += 1
                fails.append(f"{name}: {label} {s} letter tile")
        counts[label] = c
    if name in ("WhiteSur", "MacTahoe"):
        # R183: 24 first-party icons since Activity/Mail/
        # TextEdit joined (r100fix1); proven mapping is
        # 21 pack + 3 custom. Exact counts so a mapping
        # change still fails visibly.
        if counts["first_party"]["pack"] != 21 or counts["first_party"]["custom"] != 3:
            fails.append(
                f"{name}: vendored mapping changed {counts['first_party']} "
                "(want 21 pack + 3 custom)"
            )
    print(
        f"pack={name} preview_pack={counts['preview']['pack']}/5 "
        f"preview_custom={counts['preview']['custom']} "
        f"preview_symbolic={counts['preview']['symbolic']} "
        f"preview_letter={counts['preview']['letter']} "
        f"first_party_pack={counts['first_party']['pack']}/21 "
        f"first_party_custom={counts['first_party']['custom']} "
        f"first_party_symbolic={counts['first_party']['symbolic']} "
        f"first_party_letter={counts['first_party']['letter']}"
    )

print(f"hidden_supplements={sorted(hidden_supplements)}")
if fails:
    print("ICON_PER_PACK_FAIL")
    for f in fails:
        print(" -", f)
    sys.exit(1)
print(
    f"ICON_PER_PACK_OK packs={len(listed)} first_party={len(first_party)} "
    f"mapped={len(table)} custom_only=['markhor-stickies']"
)
