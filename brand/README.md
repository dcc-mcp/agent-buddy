# DCC Buddy brand kit

[Light](lockup-light.svg) · [Dark](lockup-dark.svg) · [Single ink](lockup-mono.svg) · [Windows icon](../crates/agent-buddy-daemon/studio/brand/app.ico) · [Companion profiles](../docs/PERSONAL-ASSISTANTS.md)

Use the companion emblem with a square eye, a round eye and a diamond. DCC Buddy also has a desktop application with its own framing symbol. This package uses the overlay emblem from the first-party DCC-MCP Artwork Studio candidate 0.2.0-rc.1, directory `studio/brand/buddy`. The [local design data](../crates/agent-buddy-daemon/studio/system.json) identifies the cast, status art, layout and theme.

| Use | Files |
| --- | --- |
| Wordmark at 192 px or wider | [Light](lockup-light.svg), [dark](lockup-dark.svg), [mono](lockup-mono.svg) |
| Symbol at 16 px or wider | [Light](mark-light.svg), [dark](mark-dark.svg), [mono](mark-mono.svg) |
| Unknown backgrounds | [App tile](agent-buddy-app-icon.svg), [16–1024 px exports](png/), [seven-size icon](ico/agent-buddy.ico) |
| Menu bar and tray | [Black template](agent-buddy-tray-template.svg), [white](agent-buddy-tray-light.svg) |

Keep clear space of at least one eighth of the symbol width. Use text below 16 px. The two Windows binaries embed the same seven-size icon. The existing `agent-buddy-*` filenames remain available. Bright tile exports swap ink and ivory. Tray variants use black or white masks from the single-ink mark. All other Studio tiles and lockups use the supplied artwork. The role colors, crown and pet shapes belong to the characters.

## Offline verification

With an existing local Artwork checkout and its pinned Node dependencies, run the following from the repository root.

```sh
node scripts/verify-artwork.mjs --artwork ../artwork
node brand/sync-studio.mjs ../artwork --check
node scripts/deploy-motion.mjs --artwork ../artwork --check
```

The first check compares [the source lock](../artwork.lock.json) with local mirrors, the Artwork checkout and its pinned commit. Use the full 40-character commit ID in `revision`. During an isolated review only, a null revision requires explicit `--candidate --artwork <directory>` and verifies files without certifying a commit. A candidate needs a real revision and the normal checks before integration.

The Studio check verifies the [local manifest](studio-manifest.json), three nine-frame portraits, 15 lead pet poses and the seven [R2 specialists](../docs/assets/voxy/specialists-r2.png) with five poses each. It also checks the 35 specialist PNGs and seven skin definitions against the frozen Artwork `studio/specialists/review.json` digests. Source SVG and JSON use LF for hashing. Binary files are compared byte for byte. Run `node --test docs/tests/studio-assets.test.cjs` to check the vendored files without a checkout.

Use `--manifest-only` to update only the local manifest after verifying the mirrors. For an intentional brand update omit `--check` and review the diff. This never rewrites the supplied character images. No runtime or release build fetches artwork. Source grids live in `studio/portraits/sources`, with crop metadata beside the original frames. The comparison images in the [motion study](../examples/personal-assistant/README.md) are offline proofs. Release and platform sign-off remain separate.

The Python logo generators reproduce an older Voxy geometry study under `build/legacy`. See the [historical distribution RFC](../docs/RFC-0002-product-distribution-and-cli.md) for earlier assumptions.
