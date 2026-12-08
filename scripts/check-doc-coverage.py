#!/usr/bin/env python3
"""Check the book's feature graph and its generated map."""

import argparse
from collections import defaultdict
from itertools import combinations
from pathlib import Path, PurePosixPath
import re
import sys
import tomllib


ROOT = Path(__file__).resolve().parents[1]
BOOK = ROOT / "book"
SOURCE = BOOK / "src"
MANIFEST = BOOK / "feature-graph.toml"
INDEX = SOURCE / "reference/feature-map.md"
STATES = {"available", "conditional", "planned"}
ID = re.compile(r"[a-z][a-z0-9]*(?:[-.][a-z0-9]+)*")
SUMMARY_LINK = re.compile(r"\]\(([^)]+\.md)\)")
HEADING = re.compile(r"^#{1,6} +(.+)$", re.MULTILINE)
FENCE = re.compile(r"^(?:`{3,}|~{3,}).*?^(?:`{3,}|~{3,})[ \t]*$", re.MULTILINE | re.DOTALL)
TUI_ACTION = re.compile(r'^\s*([A-Z][A-Za-z0-9]*) => "([^"\n]+)", \[([^\]]*)\]', re.MULTILINE)
TUI_ACTION_BINDING = re.compile(r"\.register_action\(\s*ActionId::([A-Za-z0-9]+)")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def local_path(root, relative):
    path = PurePosixPath(relative)
    require(not path.is_absolute() and ".." not in path.parts and bool(path.parts),
            f"expected a local path under {root.name}: {relative}")
    result = root / path
    require(result.is_file(), f"missing file: {result.relative_to(ROOT)}")
    return result


def evidence(identifier, spec):
    relative, _, phrase = spec.partition("::")
    path = local_path(ROOT, relative)
    if phrase:
        require(phrase in path.read_text(encoding="utf-8"),
                f"{identifier}: source phrase {phrase!r} missing from {relative}")


def slug(heading):
    return re.sub(r"[^\w\- ]", "", heading.lower()).replace(" ", "-")


def page_link(section, prefix=".."):
    relative, _, heading = section.partition("::")
    return f"{prefix}/{relative}#{slug(heading)}"


def check_dependencies(concepts):
    visited, active = set(), set()

    def visit(identifier):
        if identifier in visited:
            return
        require(identifier not in active, f"prerequisite cycle at {identifier}")
        active.add(identifier)
        for requirement in concepts[identifier]["needs"]:
            visit(requirement)
        active.remove(identifier)
        visited.add(identifier)

    for identifier in concepts:
        visit(identifier)


def command_variants(rust, enum):
    body = rust.split(f"pub enum {enum} {{", 1)[1].split("\n}", 1)[0]
    variants = re.findall(r"^    ([A-Z][A-Za-z0-9]*)[ ,(\n]", body, re.MULTILINE)
    require(variants, f"empty command inventory for {enum}")
    return {re.sub(r"(?<!^)(?=[A-Z])", "-", variant).lower() for variant in variants}


def check_cli_subcommands(cli_reference):
    groups = {
        "project": {"ProjectCommand": "project", "ProjectBundleCommand": "project bundle"},
        "inspect": {"InspectAction": "inspect"},
        "packages": {"PackagesAction": "packages"},
        "history": {"HistoryAction": "history"},
        "plugin": {"PluginCommand": "plugin"},
        "recipes": {"RecipesAction": "recipes"},
        "olog": {"OlogAction": "olog", "OlogInstanceQuery": "olog query"},
        "genres": {"GenresAction": "genres", "ActivationAction": "genres punctuations"},
        "transforms": {"TransformsAction": "transforms"},
        "tunings": {"TuningsAction": "tunings"},
        "midi": {"MidiCommand": "midi"},
    }
    for module, inventories in groups.items():
        rust = (ROOT / f"crates/neume-cli/src/{module}.rs").read_text(encoding="utf-8")
        for enum, path in inventories.items():
            prefixes = ("genres punctuations", "genres role-schemes") if enum == "ActivationAction" else (path,)
            for command in command_variants(rust, enum):
                for prefix in prefixes:
                    route = f"{prefix} {command}"
                    alternatives = [route]
                    if enum in {"InspectAction", "HistoryAction", "OlogAction", "PluginCommand", "MidiCommand"}:
                        alternatives.append(command)
                    elif enum == "OlogInstanceQuery":
                        alternatives.append(f"query {command}")
                    elif enum == "RecipesAction":
                        alternatives.append(f"{prefix} --axis AXIS {command}")
                    pattern = "|".join(map(re.escape, alternatives))
                    require(re.search(rf"[`|](?:neume )?(?:{pattern})(?=[ `|])", cli_reference),
                            f"CLI reference omits {route}")


def tui_command_registrations():
    catalog = (ROOT / "crates/neume-app/src/actions.rs").read_text(encoding="utf-8")
    registrations = {}
    identifiers = set()
    names = set()
    for identifier, name, aliases in TUI_ACTION.findall(catalog):
        aliases = re.findall(r'"([^"\n]+)"', aliases)
        require(identifier not in identifiers, f"duplicate TUI action identity {identifier}")
        identifiers.add(identifier)
        for spelling in (name, *aliases):
            require(spelling not in names, f"duplicate TUI command spelling :{spelling}")
            names.add(spelling)
        registrations[name] = aliases
    require(registrations, "empty TUI command inventory")

    command_dir = ROOT / "crates/neume-tui/src/commands"
    bindings = set()
    for path in sorted(command_dir.glob("*.rs")):
        rust = path.read_text(encoding="utf-8")
        for identifier in TUI_ACTION_BINDING.findall(rust):
            require(identifier not in bindings, f"duplicate TUI handler binding for {identifier}")
            bindings.add(identifier)
    require(bindings == identifiers,
            f"TUI handler bindings differ from the catalog. Missing: {sorted(identifiers - bindings)}. "
            f"Unknown: {sorted(bindings - identifiers)}.")
    return registrations


def check_tui_commands():
    tui_reference = (SOURCE / "reference/tui.md").read_text(encoding="utf-8")
    commands = {name for command, aliases in tui_command_registrations().items() for name in (command, *aliases)}
    for command in sorted(commands):
        require(re.search(rf"`:{re.escape(command)}(?=[ `])", tui_reference),
                f"TUI reference omits :{command}")


def validate(manifest):
    require(manifest["version"] == 1, "unknown graph version")
    concepts = manifest["concepts"]
    contexts = manifest["contexts"]
    summary = (SOURCE / "SUMMARY.md").read_text(encoding="utf-8")
    navigation = set(SUMMARY_LINK.findall(summary))
    require("reference/feature-map.md" in navigation, "feature map is absent from SUMMARY.md")

    compatibility = set()
    memberships = defaultdict(set)
    for name, context in contexts.items():
        evidence(name, context["source"])
        members = context["members"]
        require(len(members) == len(set(members)), f"{name}: repeated context members")
        require(set(members) <= concepts.keys(), f"{name}: unknown context member")
        require(context["reason"].strip(), f"{name}: explain the co-teaching relation")
        for member in members:
            memberships[member].add(name)
        compatibility.update(frozenset(pair) for pair in combinations(members, 2))

    pages = defaultdict(list)
    for identifier, concept in concepts.items():
        require(ID.fullmatch(identifier), f"malformed concept ID: {identifier}")
        require(concept["status"] in STATES, f"{identifier}: unknown feature status")
        require(concept["title"].strip(), f"{identifier}: missing title")
        needs = concept["needs"]
        require(len(set(needs)) == len(needs), f"{identifier}: duplicate prerequisite")
        require(set(needs) <= concepts.keys(), f"{identifier}: unknown prerequisite")
        require(memberships[identifier], f"{identifier}: no source-anchored context")
        if concept["status"] == "available":
            require(all(concepts[need]["status"] != "planned" for need in needs),
                    f"{identifier}: implemented feature depends on a planned prerequisite")
        evidence(identifier, concept["source"])
        for need in needs:
            compatibility.add(frozenset((identifier, need)))

        relative, separator, heading = concept["page"].partition("::")
        require(separator and heading, f"{identifier}: supply an exact Markdown heading")
        require(relative in navigation, f"{identifier}: {relative} is absent from SUMMARY.md")
        path = local_path(SOURCE, relative)
        headings = HEADING.findall(FENCE.sub("", path.read_text(encoding="utf-8")))
        require(heading in headings, f"{identifier}: heading {heading!r} not present in {relative}")
        pages[relative].append(identifier)

    check_dependencies(concepts)
    for relative, members in pages.items():
        for first, second in combinations(members, 2):
            require(frozenset((first, second)) in compatibility,
                    f"{relative}: {first} and {second} have no co-teaching edge")

    # These inventories have finite machine-readable boundaries. Their
    # exact membership is checked independently of the editorial graph.
    members = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["members"]
    require(set(manifest["workspace"]["members"]) == set(members), "workspace crate inventory changed")
    crate_map = (SOURCE / "reference/crate-map.md").read_text(encoding="utf-8")
    for member in members:
        require(member.rsplit("/", 1)[1] in crate_map, f"crate map omits {member}")

    cli = (ROOT / "crates/neume-cli/src/lib.rs").read_text(encoding="utf-8")
    actual_cli = command_variants(cli, "Command")
    declared_cli = set(manifest["cli"]["commands"])
    require(actual_cli == declared_cli, f"CLI inventory changed: {sorted(actual_cli ^ declared_cli)}")
    cli_reference = (SOURCE / "reference/cli.md").read_text(encoding="utf-8")
    for command in declared_cli:
        require(re.search(rf"`(?:neume )?{re.escape(command)}(?:[ `]|$)", cli_reference, re.MULTILINE),
                f"CLI reference omits {command}")
    check_cli_subcommands(cli_reference)
    check_tui_commands()

    python = (ROOT / "crates/neume-py/src/lib.rs").read_text(encoding="utf-8")
    actual_python = set(re.findall(r"wrap_pyfunction!\((\w+),", python))
    declarations = manifest["python"]["functions"]
    require(actual_python == declarations.keys(),
            f"Python exported function inventory changed: {sorted(actual_python ^ declarations.keys())}")
    python_reference = (SOURCE / "reference/python.md").read_text(encoding="utf-8")
    for function in declarations.values():
        require(f"`{function}" in python_reference, f"Python reference omits {function}")
    for cls in re.findall(r"add_class::<Py(\w+)>\(", python):
        require(re.search(rf"`{cls}(?=[(`])", python_reference), f"Python reference omits {cls}")

    return concepts, pages


def render(manifest, concepts, pages):
    groups = manifest["feature_map"]
    assigned = [page for group in groups.values() for page in group["pages"]]
    require(len(set(assigned)) == len(assigned), "feature map assigns a page to more than one group")
    require(set(assigned) == pages.keys(),
            f"feature map page assignments differ: {sorted(set(assigned) ^ pages.keys())}")

    lines = [
        "# Feature map",
        "",
        "<!-- Generated by scripts/check-doc-coverage.py. Edit book/feature-graph.toml. -->",
        "",
        "Find a setting, language form, or command by topic.",
        "[How-to guides](../how-to/index.md)",
        "",
    ]
    for group in groups.values():
        lines.append(f"- [{group['title']}](#{slug(group['title'])})")
    lines.append("")
    for group in groups.values():
        lines += [f"## {group['title']}", ""]
        for page in group["pages"]:
            for identifier in pages[page]:
                concept = concepts[identifier]
                if concept["status"] != "planned":
                    lines.append(f'- <a id="{identifier}"></a>[{concept["title"]}]({page_link(concept["page"])})')
        lines.append("")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="regenerate the feature map after editing the graph")
    args = parser.parse_args()
    try:
        manifest = tomllib.loads(MANIFEST.read_text(encoding="utf-8"))
        concepts, pages = validate(manifest)
        generated = render(manifest, concepts, pages)
        if args.write:
            INDEX.write_text(generated, encoding="utf-8")
        else:
            require(INDEX.is_file() and INDEX.read_text(encoding="utf-8") == generated,
                    "feature map is stale; run python3 scripts/check-doc-coverage.py --write")
    except (ValueError, OSError, KeyError, AttributeError, TypeError, IndexError) as error:
        print(f"Documentation coverage: {error}", file=sys.stderr)
        return 1
    print(f"Documentation coverage: {len(concepts)} concepts on {len(pages)} canonical pages")
    return 0


if __name__ == "__main__":
    sys.exit(main())
