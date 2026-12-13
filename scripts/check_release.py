"""Reject a release if the public package names or versions disagree (Python 3.11+)."""

import argparse
import json
from pathlib import Path
import re
import tomllib


ROOT = Path(__file__).resolve().parents[1]


def _unquote_yaml_scalar(raw: str) -> str:
    text = raw.strip()
    for quote in ('"', "'"):
        if text.startswith(quote):
            end = text.find(quote, 1)
            if end != -1:
                return text[1:end].strip()
    if ' #' in text:
        text = text.split(' #', 1)[0]
    return text.strip()


def parse_skill_frontmatter(markdown: str) -> dict[str, str | None] | None:
    """Parse SKILL.md YAML frontmatter mappings with the same precedence as skill_sync.rs."""
    lines = markdown.splitlines()
    if not lines or lines[0].strip() != '---':
        return None
    fm_lines: list[str] = []
    closed = False
    for line in lines[1:]:
        if line.strip() in ('---', '...'):
            closed = True
            break
        fm_lines.append(line)
    if not closed:
        return None

    root: dict[str, object] = {}
    stack: list[tuple[int, dict[str, object]]] = [(-1, root)]
    block_indent: int | None = None

    for line in fm_lines:
        stripped = line.strip()
        indent = len(line) - len(line.lstrip(' '))

        if block_indent is not None:
            if not stripped or indent > block_indent:
                continue
            block_indent = None

        if not stripped or stripped.startswith('#'):
            continue

        while len(stack) > 1 and indent <= stack[-1][0]:
            stack.pop()

        if ':' not in stripped:
            continue
        raw_key, raw_val = stripped.split(':', 1)
        key = raw_key.strip()
        val_raw = raw_val.strip()
        current_map = stack[-1][1]

        if not val_raw or val_raw.startswith('#'):
            nested: dict[str, object] = {}
            current_map[key] = nested
            stack.append((indent, nested))
        elif re.match(r'^[|>][+-]?\d*$', val_raw):
            current_map[key] = '<block>'
            block_indent = indent
        else:
            current_map[key] = _unquote_yaml_scalar(val_raw)

    def _get_str(mapping: object, *keys: str) -> str | None:
        cur: object = mapping
        for k in keys:
            if not isinstance(cur, dict):
                return None
            cur = cur.get(k)
        return cur if isinstance(cur, str) and cur else None

    return {
        'name': _get_str(root, 'name'),
        'version': (
            _get_str(root, 'metadata', 'dcc-mcp', 'version')
            or _get_str(root, 'metadata', 'dcc_mcp', 'version')
            or _get_str(root, 'version')
        ),
        'homepage': (
            _get_str(root, 'metadata', 'openclaw', 'homepage')
            or _get_str(root, 'homepage')
        ),
    }


def check(tag=None):
    def toml(path):
        with (ROOT / path).open('rb') as stream:
            return tomllib.load(stream)

    workspace = toml('Cargo.toml')['workspace']
    version = workspace['package']['version']
    py = toml('python/pyproject.toml')['project']
    js = json.loads((ROOT / 'js/package.json').read_text(encoding='utf-8'))
    cpp = (ROOT / 'cpp/CMakeLists.txt').read_text(encoding='utf-8')
    errors = []
    if tag is not None and tag != f'v{version}':
        errors.append(f'tag {tag!r} does not match v{version}')
    for directory, package in [('python', py), ('js', js)]:
        if (package['name'], package['version']) != ('agent-buddy', version):
            errors.append(f'{directory}: expected agent-buddy {version}')
    if not re.search(r'project\(agent_buddy\s+VERSION\s+' + re.escape(version) + r'\s', cpp):
        errors.append(f'cpp: expected agent_buddy {version}')
    for name in ['agent-buddy-protocol', 'agent-buddy-client', 'agent-buddy-daemon']:
        member = f'crates/{name}'
        crate = toml(f'{member}/Cargo.toml')
        if (member not in workspace['members'] or crate['package']['name'] != name
                or crate['package']['version'] != {'workspace': True}):
            errors.append(f'{name}: does not use workspace name/version')
        if name != 'agent-buddy-daemon' and workspace['dependencies'][name]['version'] != version:
            errors.append(f'{name}: workspace dependency version is stale')
    manifest_path = ROOT / '.release-please-manifest.json'
    config_path = ROOT / 'release-please-config.json'
    if manifest_path.exists():
        manifest = json.loads(manifest_path.read_text(encoding='utf-8'))
        if manifest.get('.') != version:
            errors.append(f'.release-please-manifest.json: expected {version}, got {manifest.get(".")!r}')
    if config_path.exists():
        config = json.loads(config_path.read_text(encoding='utf-8'))
        extra_paths = {
            entry.get('path')
            for entry in config.get('packages', {}).get('.', {}).get('extra-files', [])
            if isinstance(entry, dict)
        }
        required_paths = {
            'Cargo.toml',
            'python/pyproject.toml',
            'js/package.json',
            'cpp/CMakeLists.txt',
            'skills/agent-buddy-driver/SKILL.md',
            'skills/voxy-asset-kit/SKILL.md',
            'skills/voxy-behavior-port/SKILL.md',
        }
        missing_paths = sorted(required_paths - extra_paths)
        if missing_paths:
            errors.append(f'release-please-config.json: missing extra-files {missing_paths}')

    for skill in ('agent-buddy-driver', 'voxy-asset-kit', 'voxy-behavior-port'):
        skill_md = (ROOT / 'skills' / skill / 'SKILL.md').read_text(encoding='utf-8')
        fm = parse_skill_frontmatter(skill_md)
        expected_hp = f'https://github.com/dcc-mcp/agent-buddy/blob/main/skills/{skill}/SKILL.md'
        if fm is None:
            errors.append(f'skills/{skill}: missing or invalid YAML frontmatter')
            continue
        if fm['name'] != skill:
            errors.append(f'skills/{skill}: missing name {skill} (got {fm["name"]!r})')
        if fm['version'] != version:
            errors.append(f'skills/{skill}: expected version {version}, got {fm["version"]!r}')
        if fm['homepage'] != expected_hp:
            errors.append(f'skills/{skill}: expected official homepage {expected_hp}, got {fm["homepage"]!r}')
    if errors:
        raise ValueError('; '.join(errors))
    return version


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--tag', help='expected Git tag, e.g. v0.3.0')
    try:
        print(f'DCC Buddy {check(parser.parse_args().tag)}: release identities agree')
    except ValueError as error:
        parser.exit(1, f'{error}\n')
