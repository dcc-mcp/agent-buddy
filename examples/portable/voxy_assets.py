#!/usr/bin/env python3
"""Zero-dependency Python 3 reader for the Voxy sprite/FX asset index.

Works against either an Agent Buddy git checkout or an extracted portable kit ZIP.
Does not require Node.js, ImageMagick, agent-buddy-daemon, or third-party packages.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any


def default_root() -> Path:
    return Path(__file__).resolve().parents[2]


def load_index(root: Path) -> tuple[Path, dict[str, Any]]:
    sprites_dir = (root / "docs" / "design" / "sprites").resolve()
    index_path = sprites_dir / "index.v1.json"
    if not index_path.is_file():
        raise SystemExit(f"voxy_assets: missing {index_path}; pass --root <checkout-or-kit-dir>")
    data = json.loads(index_path.read_text(encoding="utf-8"))
    if data.get("schema") != "voxy.asset-index.v1" or not isinstance(data.get("entries"), list):
        raise SystemExit(f"voxy_assets: unexpected index schema in {index_path}")
    return sprites_dir, data


def safe_asset_path(sprites_dir: Path, rel: str) -> Path:
    if not rel or ".." in Path(rel).parts or Path(rel).is_absolute():
        raise SystemExit(f"voxy_assets: unsafe relative asset path {rel!r}")
    target = (sprites_dir / rel).resolve()
    try:
        target.relative_to(sprites_dir)
    except ValueError as exc:
        raise SystemExit(f"voxy_assets: asset escapes sprites directory: {rel!r}") from exc
    if not target.is_file():
        raise SystemExit(f"voxy_assets: missing asset file {target}")
    return target


def cmd_list(args: argparse.Namespace) -> int:
    _, data = load_index(Path(args.root))
    filters = {
        "kind": args.kind,
        "profile": args.profile,
        "role": args.role,
        "state": args.state,
        "effect": args.effect,
        "gate": args.gate,
    }
    matches = [
        entry
        for entry in data["entries"]
        if all(val is None or entry.get(key) == val for key, val in filters.items())
    ]
    print(json.dumps(matches, ensure_ascii=False, indent=2))
    return 0


def cmd_info(args: argparse.Namespace) -> int:
    sprites_dir, data = load_index(Path(args.root))
    entry = next((e for e in data["entries"] if e.get("id") == args.id), None)
    if entry is None:
        raise SystemExit(f"voxy_assets: unknown asset id {args.id!r}")
    svg_path = safe_asset_path(sprites_dir, entry["svg"])
    strip_path = safe_asset_path(sprites_dir, entry["strip"]) if entry.get("strip") else None
    result = {
        "entry": entry,
        "resolved": {
            "svg": str(svg_path),
            "strip": str(strip_path) if strip_path else None,
        },
    }
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return 0


def cmd_copy(args: argparse.Namespace) -> int:
    sprites_dir, data = load_index(Path(args.root))
    entry = next((e for e in data["entries"] if e.get("id") == args.id), None)
    if entry is None:
        raise SystemExit(f"voxy_assets: unknown asset id {args.id!r}")
    if args.strip:
        if not entry.get("strip"):
            raise SystemExit(f"voxy_assets: {args.id!r} has no horizontal strip (FX entries are single frames)")
        src = safe_asset_path(sprites_dir, entry["strip"])
    else:
        src = safe_asset_path(sprites_dir, entry["svg"])

    out_path = Path(args.out).resolve()
    if out_path.suffix.lower() != ".svg":
        raise SystemExit("voxy_assets: --out must end with .svg")
    if out_path.exists():
        raise SystemExit(f"voxy_assets: refusing to overwrite existing file {out_path}")
    if not out_path.parent.is_dir():
        raise SystemExit(f"voxy_assets: parent directory does not exist: {out_path.parent}")

    # Exclusive creation ("xb") prevents accidental overwrite.
    with out_path.open("xb") as dst:
        dst.write(src.read_bytes())
    print(f"Copied {src.name} -> {out_path}")
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Read, filter, and copy Voxy SVG sprites/FX by stable ID (Python 3 stdlib only)."
    )
    parser.add_argument(
        "--root",
        default=str(default_root()),
        help="Path to agent-buddy checkout or extracted portable kit root.",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_list = sub.add_parser("list", help="Filter entries from index.v1.json as JSON.")
    p_list.add_argument("--kind", choices=["sprite", "fx"])
    p_list.add_argument("--profile", choices=["classic", "fold"])
    p_list.add_argument("--role")
    p_list.add_argument("--state")
    p_list.add_argument("--effect")
    p_list.add_argument("--gate")
    p_list.set_defaults(func=cmd_list)

    p_info = sub.add_parser("info", help="Show one entry and verify its SVG file path(s).")
    p_info.add_argument("id", help="Stable asset ID, e.g. sprite.fold.model.work or fx.verified-check.1")
    p_info.set_defaults(func=cmd_info)

    p_copy = sub.add_parser("copy", help="Copy one SVG (or sprite strip) to a NEW .svg path without overwriting.")
    p_copy.add_argument("id", help="Stable asset ID.")
    p_copy.add_argument("--strip", action="store_true", help="Copy the 4-frame horizontal strip instead of frame 0.")
    p_copy.add_argument("--out", required=True, help="Destination .svg path (must not already exist).")
    p_copy.set_defaults(func=cmd_copy)
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    sys.exit(main())
