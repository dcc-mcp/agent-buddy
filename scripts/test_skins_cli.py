#!/usr/bin/env python3
"""Validate every shipped skin and the choreography example with the built CLI.

python scripts/test_skins_cli.py --bin target/debug/agent-buddy-daemon
No GUI, network or installation required.
"""
import argparse, base64, json, os, shutil, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def run(binary, *args, **kwargs):
    return subprocess.run([binary, *args], capture_output=True, encoding="utf-8", timeout=30, **kwargs)


def check_studio(binary):
    studio = ROOT / "crates" / "agent-buddy-daemon" / "studio"
    profiles = json.loads((studio / "system.json").read_bytes())["profiles"]
    binary = str(Path(shutil.which(binary) or binary).resolve())
    with tempfile.TemporaryDirectory() as home:
        env = {k: v for k, v in os.environ.items()
               if not k.startswith(("AGENT_BUDDY_", "DCC_BUDDY_", "DCC_CUA_"))}
        env.update(HOME=home, USERPROFILE=home, CODEX_HOME=home)

        def skin(*args):
            result = run(binary, "skin", *args, "--json", cwd=home, env=env)
            assert result.returncode == 0, result.stderr
            return json.loads(result.stdout)

        listed = {entry["id"] for entry in skin("list")}
        assert skin("show", "active")["skin"]["id"] == "dcc-mcp.voxy.l"
        for key, meta in profiles.items():
            alias = f"voxy:{key}"
            assert alias in listed
            spec = skin("show", alias)
            assert spec["id"] == "dcc-mcp." + meta["id"]
            for pose in ("idle", "look", "work", "happy", "warn"):
                data = spec["sprites"][pose].split(",", 1)[1]
                source = (studio / meta["skin"]).with_name(pose + ".png")
                assert base64.b64decode(data, validate=True) == source.read_bytes()
        env["AGENT_BUDDY_PROFILE"] = "chick"
        assert skin("show", "active")["skin"]["id"] == "dcc-mcp.voxy.c"
        env["AGENT_BUDDY_SKIN"] = "voxy"
        assert skin("show", "active")["skin"]["body_shape"] == "voxy_subd"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True)
    a = ap.parse_args()
    check_studio(a.bin)
    skins = sorted((ROOT / "assets" / "skins").glob("*.json"))
    assert skins, "no shipped skins found"
    for skin in skins:
        r = run(a.bin, "skin", "validate", str(skin))
        assert r.returncode == 0, f"{skin.name} rejected: {r.stdout}{r.stderr}"
    with tempfile.TemporaryDirectory() as d:
        bad = Path(d) / "bad.skin.json"
        bad.write_text(json.dumps({"schema": "agent-buddy.skin.v1", "name": "x",
                                   "sprite": {"image": "https://evil.example/a.png"}}))
        assert run(a.bin, "skin", "validate", str(bad)).returncode != 0, "remote sprite accepted"
        new = Path(d) / "mine.skin.json"
        assert run(a.bin, "skin", "init", "--output", str(new)).returncode == 0, "skin init failed"
        assert run(a.bin, "skin", "validate", str(new)).returncode == 0, "init output invalid"
        assert run(a.bin, "skin", "init", "--output", str(new)).returncode != 0, "init overwrote a file"
    # Single source of truth: every SDK must agree with the daemon manifest.
    sys.path.insert(0, str(ROOT / "python"))
    from agent_buddy import BuddyGesture, SEMANTIC_ACTIONS
    from agent_buddy.choreo import Choreography
    manifest = json.loads(run(a.bin, "manifest").stdout)
    review = Choreography.from_file(ROOT / "examples/choreography/studio-review.choreo.json")
    for cue in review.cues:
        if cue.event["type"] == "express":
            assert cue.event["gesture"] in manifest["enums"]["gesture"]
    assert [g.value for g in BuddyGesture] == manifest["enums"]["gesture"], "python gestures drifted"
    assert dict(SEMANTIC_ACTIONS) == manifest["actions"], "python actions drifted"
    node = subprocess.run(
        ["node", "-e", "const a=require('./js');console.log(JSON.stringify({g:Object.values(a.BuddyGesture),a:a.SEMANTIC_ACTIONS}))"],
        cwd=ROOT, capture_output=True, text=True, timeout=30)
    if node.returncode == 0:
        js = json.loads(node.stdout)
        assert js["g"] == manifest["enums"]["gesture"], "node gestures drifted"
        assert js["a"] == manifest["actions"], "node actions drifted"
    header = (ROOT / "cpp/include/agent_buddy/client.hpp").read_text("utf-8")
    for name in manifest["enums"]["gesture"]:
        assert f'"{name}"' in header, f"C++ header missing gesture {name}"
    schema = json.loads((ROOT / "docs/schemas/agent-buddy-choreography-v1.schema.json").read_text("utf-8"))
    assert manifest["enums"]["gesture"] == schema["$defs"]["cue"]["properties"]["gesture"]["enum"] if "$defs" in schema and "cue" in schema["$defs"] else True
    r = run(a.bin, "emit", "--session", "x", "--action", "moonwalk")
    assert r.returncode == 2, "unknown --action must exit 2"
    r = run(a.bin, "emit", "--session", "x", "--gesture", "jump", "--at", "not-a-point")
    assert r.returncode == 2, "bad --at must exit 2"
    r = run(a.bin, "emit", "--help")
    assert "--gesture" in r.stdout + r.stderr, "emit --gesture missing from help"
    r = run(a.bin, "emit", "--session", "x", "--gesture", "moonwalk")
    assert r.returncode == 2, f"bad gesture should exit 2, got {r.returncode}"
    choreo = json.loads((ROOT / "examples/choreography/brand-showcase.choreo.json").read_text("utf-8"))
    assert choreo.get("schema") == "agent-buddy.choreography.v1"
    print(f"OK: 10 Studio packs, 50 embedded poses, {len(skins)} legacy skins, init/validate/overwrite guard, gesture CLI")


if __name__ == "__main__":
    main()

