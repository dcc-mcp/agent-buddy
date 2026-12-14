"""Check both native archive formats from a downstream installer's perspective."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile

from check_release import check, parse_skill_frontmatter
from package_release import MOTION, stage_motion


PACKAGER = Path(__file__).with_name('package_release.py').resolve()


class ReleaseContract(unittest.TestCase):
    def test_reject_mismatched_tag(self):
        with self.assertRaisesRegex(ValueError, 'tag'):
            check('v0.0.0-wrong')

    def test_reject_corrupt_motion_pack(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            source = root / 'source'
            stage_motion(MOTION, source)
            (source / 'classic/idle.webp').write_bytes(b'broken')
            with self.assertRaisesRegex(ValueError, 'classic/idle.webp'):
                stage_motion(source, root / 'pack')
            manifest = source / 'manifest.json'
            data = json.loads(manifest.read_bytes())
            data['actors']['classic']['idle'].update(bytes=6, sha256=hashlib.sha256(b'broken').hexdigest())
            manifest.write_text(json.dumps(data))
            with self.assertRaisesRegex(ValueError, 'Artwork lock'):
                stage_motion(source, root / 'rehashed')

    def test_archives_match_install_manifests(self):
        version = check()
        tag = 'v' + version
        for target, ext, archive in [('x86_64-pc-windows-msvc', '.exe', 'zip'),
                                     ('x86_64-unknown-linux-gnu', '', 'tar.gz')]:
            with self.subTest(target=target), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                binaries = root / 'build-output' / target / 'release'
                binaries.mkdir(parents=True)
                for name in ('agent-buddy', 'agent-buddy-daemon'):
                    (binaries / (name + ext)).write_bytes(name.encode())
                (root / 'assets/skins').mkdir(parents=True)
                (root / 'assets/skins/example.json').write_text('{}')
                for skill in ('agent-buddy-driver', 'voxy-asset-kit', 'voxy-behavior-port'):
                    (root / 'skills' / skill).mkdir(parents=True)
                    (root / 'skills' / skill / 'SKILL.md').write_text(
                        f'---\nname: {skill}\nmetadata:\n  dcc-mcp:\n    version: {version}\n'
                        f'  openclaw:\n    homepage: https://github.com/dcc-mcp/agent-buddy/blob/main/skills/{skill}/SKILL.md\n---\n',
                        encoding='utf-8',
                    )
                for name in ('README.md', 'LICENSE'):
                    (root / name).write_text(name)
                env = dict(os.environ, INPUT_TAG=tag, CARGO_TARGET_DIR=str(root / 'build-output'),
                           TARGET=target, BIN_EXT=ext, ARCHIVE_EXT=archive, REPO='dcc-mcp/agent-buddy',
                           CLI_ASSET='agent-buddy-test' + ext, DAEMON_ASSET='agent-buddy-daemon-test' + ext)
                subprocess.run([sys.executable, str(PACKAGER)], cwd=root, env=env, check=True)
                dist = root / 'dist'
                # Core's `components ensure dcc-buddy` consumes the canonical
                # dcc-buddy manifest, archive and daemon executable.
                manifest = json.loads((dist / f'dcc-buddy-install-manifest-{target}.json').read_bytes())
                self.assertEqual((manifest['name'], manifest['version'], manifest['target']),
                                 ('dcc-buddy', version, target))
                filename = f'dcc-buddy-{version}-{target}.{archive}'
                asset = manifest['asset']
                self.assertEqual(asset['name'], filename)
                self.assertEqual(asset['url'], f'https://github.com/dcc-mcp/dcc-buddy/releases/download/{tag}/{filename}')
                self.assertEqual(asset['sha256'], hashlib.sha256((dist / filename).read_bytes()).hexdigest())
                if archive == 'zip':
                    with zipfile.ZipFile(dist / filename) as packed:
                        names = packed.namelist()
                        hashes = {n: hashlib.sha256(packed.read(n)).hexdigest() for n in names}
                else:
                    with tarfile.open(dist / filename) as packed:
                        names = [m.name for m in packed if m.isfile()]
                        hashes = {n: hashlib.sha256(packed.extractfile(n).read()).hexdigest() for n in names}
                expected = [
                    'agent-buddy' + ext,
                    'agent-buddy-daemon' + ext,
                    'dcc-buddy' + ext,
                    'dcc-buddy-daemon' + ext,
                    'README.md',
                    'LICENSE',
                    'assets/skins/example.json',
                    'skills/agent-buddy-driver/SKILL.md',
                    'skills/voxy-asset-kit/SKILL.md',
                    'skills/voxy-behavior-port/SKILL.md',
                ]
                if archive == 'zip':
                    expected.append('dcc-buddy-motion/manifest.json')
                    actors = json.loads((MOTION / 'manifest.json').read_bytes())['actors']
                    for profile, poses in actors.items():
                        for key, entry in poses.items():
                            path = f'dcc-buddy-motion/{profile}/{key}.webp'
                            expected.append(path)
                            self.assertEqual(hashes[path], entry['sha256'])
                    self.assertEqual(len(expected), 41)
                self.assertCountEqual(names, expected)
                self.assertEqual(hashes, {f['path']: f['sha256'] for f in manifest['install']['files']})

                # The legacy agent-buddy distribution is still published for
                # self-update clients and carries the same install plan.
                legacy = json.loads((dist / f'agent-buddy-install-manifest-{target}.json').read_bytes())
                self.assertEqual(legacy['name'], 'agent-buddy')
                self.assertEqual(legacy['asset']['name'], f'agent-buddy-{version}-{target}.{archive}')
                self.assertEqual(legacy['install'], manifest['install'])

    def test_skill_frontmatter_parser_matches_yaml_mapping_precedence(self):
        spoofed = (
            "---\n"
            "name: custom-skill\n"
            "description: |\n"
            "  name: agent-buddy-driver\n"
            "  metadata:\n"
            "    dcc-mcp:\n"
            "      version: 0.3.0\n"
            "    openclaw:\n"
            "      homepage: https://github.com/dcc-mcp/agent-buddy/blob/main/skills/agent-buddy-driver/SKILL.md\n"
            "---\n"
        )
        fm = parse_skill_frontmatter(spoofed)
        self.assertEqual(fm, {'name': 'custom-skill', 'version': None, 'homepage': None})

        nested = (
            "---\n"
            "name: agent-buddy-driver\n"
            "version: 0.1.0\n"
            "metadata:\n"
            "  dcc-mcp:\n"
            "    version: \"0.3.0\" # x-release-please-version\n"
            "  openclaw:\n"
            "    homepage: https://github.com/dcc-mcp/agent-buddy/blob/main/skills/agent-buddy-driver/SKILL.md\n"
            "---\n"
        )
        fm2 = parse_skill_frontmatter(nested)
        self.assertEqual(
            fm2,
            {
                'name': 'agent-buddy-driver',
                'version': '0.3.0',
                'homepage': 'https://github.com/dcc-mcp/agent-buddy/blob/main/skills/agent-buddy-driver/SKILL.md',
            },
        )


if __name__ == '__main__':
    unittest.main()
