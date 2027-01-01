# Release notes

## Unreleased — companion interactions, extensibility and choreographed recordings

- DCC Buddy keeps the existing CLI, SDK packages and v2 IPC identifiers. [Personal mode](docs/PERSONAL-ASSISTANTS.md) defaults the Windows lead to an expressive portrait and keeps all seven R2 specialist roles independent. Ordinary execution retains the portrait. Existing skins, still PNGs, explicit cursor styles and restored HUD settings remain available. Use `DCC_BUDDY_PORTRAIT=0` for pet-only mode.

### Added (work-semantic behaviors)
- 15 gestures (`run`, `dash`, `brake`, `search`, `code`, `click`, `delete`, `clean`, `tweak`, `keyframe`, `build`, `read`, `oops`, `stretch`, `yawn`) with anime-style squash/stretch, anticipation/overshoot and prop effects.
- Facing and aim: `emit --at X,Y|--hwnd N`, `target` on `express`/`act` (Python/Node); the body turns toward its target, gesture props/speed lines flip to the correct side, and a marching attention beam with a reticle marks the acted-on point.
- Semantic action verbs: `emit --action`, `act()` in Python/Node, manifest `actions` table.
- `agent-buddy-driver` skill and a stdlib stdio MCP server (`python -m agent_buddy.mcp_server`); `python -m agent_buddy.choreo play|check`.

- **Companion expressions (`express`):** a new presentation-only v2 event asks a companion for a one-shot gesture and/or speech bubble. Gestures are `wave`, `nod`, `shake`, `jump`, `spin`, `bow`, `cheer`, `think`, `love`, `shrug`, `sleep`, `wake`, `attention`; only `sleep` is sustained, the rest expire on their own. An `express` frame never changes the reduced status, never reports task success, and never grants input authority. Speech-bubble text is bounded to 96 characters and stripped of control and bidi-override characters. Every SDK exposes it — `BuddyClient::express` / `say` (Rust), `express` / `say` (Python, Node, C++), and `agent-buddy emit --gesture` / `--say`.
- **Triggers that used to be dropped now reach the body:** a resting session performing an `express` keeps a body; an ORAV phase on an otherwise idle session drives a real reaction (`observe` scans, `reflect` / `act` work, `verify` shows its result); an explicit expression is never swallowed by the silent-background-RPC filter; and an attributed interaction on an idle session is no longer parked at the resting perch.
- **Desktop-pet behaviors:** the companion now dozes off after a long idle, glances around when bored, leans in with hearts when the human pointer rubs its body, renders speech bubbles, and plays producer gestures. All are opt-out through `skin.pet` and the overlay stays 100% click-through — it senses the pointer passively and never intercepts input.
- **Open skins and brand packs:** `skin.pet`, `skin.brand` (`hud_title` replaces the on-screen HUD prefix; organization, tagline, logo and homepage are validated metadata, not drawn yet) and `effects.fx_layers` (up to 8 composable, impression/mood-gated FX elements) extend the `agent-buddy.skin.v1` contract. Out-of-range values are clamped and unsafe sources are dropped fail-closed, so a malformed pack degrades instead of breaking. New `agent-buddy skin list|validate|show|init` subcommands discover, validate, inspect and scaffold packs; `skin init` refuses to overwrite an existing file.
- **Choreographed recordings:** `agent_buddy.choreo` plays a validated JSON timeline of v2 events on an exact, repeatable schedule, with `speed` to compress or stretch it and `frames(fps)` for frame-accurate capture. Playing a choreography only emits presentation events.
- **SDK coverage:** Node and C++ gained the previously missing typed helpers (`emitInteraction`, `focus`, `spotlight`, `express`, `say`); C++ also gained an `InteractionPhase` enum.
- **Schemas:** [`docs/schemas/agent-buddy-skin-v1.schema.json`](docs/schemas/agent-buddy-skin-v1.schema.json) and [`docs/schemas/agent-buddy-choreography-v1.schema.json`](docs/schemas/agent-buddy-choreography-v1.schema.json) document both contracts. See [Build your own companion](docs/EXTENSIBILITY.md).

## [0.3.12](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.11...v0.3.12) (2026-12-31)


### Features

* **cursor:** adopt shared Artwork Buddy cursor contract ([b15b291](https://github.com/dcc-mcp/agent-buddy/commit/b15b2917865c076e9bf9c33baf33dfec234bf4dc))
* **cursor:** adopt shared Artwork Buddy cursor contract ([4bbab2a](https://github.com/dcc-mcp/agent-buddy/commit/4bbab2a35641b3c419f39d3f3a4b7675ca42e148))


### Bug Fixes

* add graceful companion hide quit and update lifecycle ([#63](https://github.com/dcc-mcp/agent-buddy/issues/63)) ([d52777d](https://github.com/dcc-mcp/agent-buddy/commit/d52777dfb03f4050fad4b8c84fcdc9ed7f6f8404))
* **ci:** prevent skipped release-please ancestor from skipping repair jobs ([2aa8081](https://github.com/dcc-mcp/agent-buddy/commit/2aa80817e7dc59e4b1a519d2110e077eb16c5e30))
* **ci:** prevent skipped release-please ancestor from skipping repair jobs ([b4c7b11](https://github.com/dcc-mcp/agent-buddy/commit/b4c7b11130bdc77d2afd50700c5ade631bce223f))
* **cursor:** gate windows-only contract helpers for non-windows clippy ([96d0363](https://github.com/dcc-mcp/agent-buddy/commit/96d03637f1a59de78bb6bd3119334cc620216497))
* **cursor:** load cursor:&lt;role&gt; skins and wire contract to overlay renderer ([ecbcb9d](https://github.com/dcc-mcp/agent-buddy/commit/ecbcb9d354edabdc24a883bc2a266b80bc9d51f7))

## [0.3.11](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.10...v0.3.11) (2026-12-30)


### Features

* expose human handoff states and scenario feedback ([23e2ed0](https://github.com/dcc-mcp/agent-buddy/commit/23e2ed0e9e9f4fccff9800743240853fa7fede5c))
* expose human handoff states and scenario feedback ([9204bd9](https://github.com/dcc-mcp/agent-buddy/commit/9204bd97a0fa4541f975942a1adae0549ef3ceda))


### Bug Fixes

* align SDK enums and keep locked studio manifest unchanged ([23ede42](https://github.com/dcc-mcp/agent-buddy/commit/23ede42d4b32de301b5e714f29cdcdfa7293fa1d))
* tighten waiting status transitions and perch rendering ([e083579](https://github.com/dcc-mcp/agent-buddy/commit/e083579a5b82c267941d01f64f2f9c3659aa172e))

## [0.3.10](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.9...v0.3.10) (2026-12-21)


### Bug Fixes

* eliminate Windows named pipe connect race in status probe ([b43d722](https://github.com/dcc-mcp/agent-buddy/commit/b43d722d37d3be55db86488dc8d27781065250a4))
* eliminate Windows named pipe connect race in status probe ([10671e3](https://github.com/dcc-mcp/agent-buddy/commit/10671e37352adbdf71478a0d291edf1621a4206e))
* restore mutable shutdown binding on non-Windows IPC listener ([187204c](https://github.com/dcc-mcp/agent-buddy/commit/187204c227f29703aa70a69a8dfd5efa5dd64bf8))

## [0.3.9](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.8...v0.3.9) (2026-12-20)


### Bug Fixes

* align demo cleanup with fifo reveal timing ([6a9922c](https://github.com/dcc-mcp/agent-buddy/commit/6a9922c4d124d6a70b277abdf8220f625632a9c0))
* avoid demo arrival pulses and drain cleanup in bounded batches ([9e42426](https://github.com/dcc-mcp/agent-buddy/commit/9e424266f1eff074c7b694234062bde64bc690a6))
* close scripted demos safely across runtimes ([bab018d](https://github.com/dcc-mcp/agent-buddy/commit/bab018dd937a1435cbb3f6d865ef3604da85ebfc))
* harden isolated choreography cleanup ([b150636](https://github.com/dcc-mcp/agent-buddy/commit/b150636106b94894cb7bc603195636aa30778ebb))
* isolate demo playback from live task receipts ([84a601d](https://github.com/dcc-mcp/agent-buddy/commit/84a601d243941e3ee19947b9ad9c736a4cac9640))
* isolate demo playback from live task receipts ([cafc76c](https://github.com/dcc-mcp/agent-buddy/commit/cafc76c889ead6cc58dec401aef863168e636db0))
* keep idle desktop companion stable across focus changes ([a3ef7fd](https://github.com/dcc-mcp/agent-buddy/commit/a3ef7fdf5fe6367c005498e2c934ae20bcd0e3d9))
* normalize desktop refresh closure formatting ([c716303](https://github.com/dcc-mcp/agent-buddy/commit/c716303863ee78c8574100e2ad6b1bf8426fe1d4))
* pin desktop companion geometry across focus changes ([b9cff18](https://github.com/dcc-mcp/agent-buddy/commit/b9cff18459302a17bc559ff13cc7f6b2acb5b01e))
* **python:** fail closed on dropped verify and keep bound work target ([97cf5ee](https://github.com/dcc-mcp/agent-buddy/commit/97cf5ee57528780ac467ea50bafc4e4f5e463dd6))
* refresh pinned desktop geometry on display changes ([7c23a10](https://github.com/dcc-mcp/agent-buddy/commit/7c23a1042a1f6ad619196d5a2fb2b359b38a3d3e))
* require matching application readback for targeted work ([f581d18](https://github.com/dcc-mcp/agent-buddy/commit/f581d18d243d315c1ce204288804da295d98dc3e))
* require matching application readback for targeted work ([168b0ad](https://github.com/dcc-mcp/agent-buddy/commit/168b0ad7c6195abe4ccf6f180fe2d85fa39fd918))
* reset and close detached demo sessions after playback ([54fc61a](https://github.com/dcc-mcp/agent-buddy/commit/54fc61aaa63ece14c82154a3a1b499761b7b4da9))
* validate desktop monitor lock during refresh ([7d07765](https://github.com/dcc-mcp/agent-buddy/commit/7d07765298ca6fadabe5cc3865e39bf01ff002cc))


### Documentation

* **readme:** disambiguate Agent Buddy H1 and link Buddy suite repos ([#53](https://github.com/dcc-mcp/agent-buddy/issues/53)) ([ac0b0b9](https://github.com/dcc-mcp/agent-buddy/commit/ac0b0b9828b047f0e73ea49c24e8488bc4b069e5))

## [0.3.8](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.7...v0.3.8) (2026-12-19)


### Features

* coordinate window companions and optimize scan rendering ([1b87c1f](https://github.com/dcc-mcp/agent-buddy/commit/1b87c1f3dcdf07ff62849f3ee4498d538749b1e8))

## [0.3.7](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.6...v0.3.7) (2026-12-15)


### Features

* add connection-owned sync emission ([5da8cd3](https://github.com/dcc-mcp/agent-buddy/commit/5da8cd3de22ab2bedff919db19a17e0b89a23c12))
* anchor tool companions outside native windows ([1c46d8c](https://github.com/dcc-mcp/agent-buddy/commit/1c46d8c0154730cf6d18e86e89a3a1fdc1c8abf1))
* animate contextual rest and single capture sweeps ([498c695](https://github.com/dcc-mcp/agent-buddy/commit/498c6955b362053b0dcd1235ff675169463aed99))
* animate DCC Buddy portraits and typed tool activity ([8fc8144](https://github.com/dcc-mcp/agent-buddy/commit/8fc8144bb30a6923f81536efe5e5edd71e1a75fc))
* animate DCC Buddy portraits and typed tool activity ([5d0bc57](https://github.com/dcc-mcp/agent-buddy/commit/5d0bc57c6cc3babad8214fd87d341bb6582af2bd))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([491b693](https://github.com/dcc-mcp/agent-buddy/commit/491b693dbd755ab52d149a503cd284a4c1241a51))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([44134f7](https://github.com/dcc-mcp/agent-buddy/commit/44134f7cf0ff7a26e754f50863baf63d806dfe87))
* **cli:** document emit enums and expose CUA session binding ([adf7f21](https://github.com/dcc-mcp/agent-buddy/commit/adf7f21bb6b4ded68dc444ca72129feb53bf16b1))
* companion expressions, work-semantic gestures, facing, open skins and demo tooling ([881c014](https://github.com/dcc-mcp/agent-buddy/commit/881c0141f0feefc5e847fec1e43ffc2ee80fa708))
* companion expressions, work-semantic gestures, facing/aim, open skins, demo tooling ([2fda66a](https://github.com/dcc-mcp/agent-buddy/commit/2fda66a984e3108090a3fba397127f963831de02))
* pass dispatched agent identity to DCC workers ([b135b94](https://github.com/dcc-mcp/agent-buddy/commit/b135b94a927531ff6c664070b0362d558c82ebf0))
* scope native actor work to its IPC connection ([4204206](https://github.com/dcc-mcp/agent-buddy/commit/42042063d32da9af69f3f4ffbb28f880b769d429))
* ship studio companions and character motion presets ([221828e](https://github.com/dcc-mcp/agent-buddy/commit/221828e586ba984a2ddfac3217d78b8498967457))
* ship studio companions and character motion presets ([049de46](https://github.com/dcc-mcp/agent-buddy/commit/049de46ff7c30bd4070b2f658629e42d0b8fb1ad))
* show when the daemon needs a restart ([76ebca7](https://github.com/dcc-mcp/agent-buddy/commit/76ebca7d16b56d4639954738ac46ca399af812e1))
* show when the daemon needs a restart ([424d31a](https://github.com/dcc-mcp/agent-buddy/commit/424d31ac184f925be28ab06cf60a3dd4ce74a1c0))
* **update:** add dcc-mcp-update-policy/v1 async self-update and paired skill sync ([#33](https://github.com/dcc-mcp/agent-buddy/issues/33)) ([41578e3](https://github.com/dcc-mcp/agent-buddy/commit/41578e340217238fdf2e67223b0412db1b53f633))


### Bug Fixes

* address re-review cues for aim resolution, beam clipping and cue timing ([c1b649c](https://github.com/dcc-mcp/agent-buddy/commit/c1b649c9efad89e9f972bf9f381c006928cb91ed))
* avoid active input visuals while waiting ([fe2f75a](https://github.com/dcc-mcp/agent-buddy/commit/fe2f75a5ce23ca270312afaec93dd2ef6231955e))
* carry cue aim coordinate space independently of body placement ([c941248](https://github.com/dcc-mcp/agent-buddy/commit/c9412488f12c3f308382cc87b7baf9df739bd15d))
* **ci:** build Agent Buddy release drafts from their verified commit ([2ddd427](https://github.com/dcc-mcp/agent-buddy/commit/2ddd4270df2bc0f0b142d7bb85f7b19b4b6e6b98))
* **ci:** build releases from the verified draft commit ([8fbbac9](https://github.com/dcc-mcp/agent-buddy/commit/8fbbac9c0f9cc5a04f1c3d19da7de5196a3e601f))
* **ci:** serialize Agent Buddy release and recovery workflows ([f8a3dcc](https://github.com/dcc-mcp/agent-buddy/commit/f8a3dccbcd412c18c9d82b7aae8287b66153273a))
* **ci:** validate the complete asset inventory before registry writes ([be454ed](https://github.com/dcc-mcp/agent-buddy/commit/be454ed3827eb037abea90c855a10fd49c8f7a7f))
* **cli:** discover live companion endpoint for ensure and status ([63b6459](https://github.com/dcc-mcp/agent-buddy/commit/63b64597f40e31e2e9f4f539c14b136a617e2b34))
* **cli:** discover live companion endpoint for ensure and status ([c3096af](https://github.com/dcc-mcp/agent-buddy/commit/c3096af52911f1b800543442b3ef221419b02ba1))
* **cli:** keep explicit endpoint authoritative for ensure/status ([9449eb8](https://github.com/dcc-mcp/agent-buddy/commit/9449eb83bae315dd94d99f4202c775cccceb970e))
* **cli:** lock endpoints configured via environment variables ([6a2ca18](https://github.com/dcc-mcp/agent-buddy/commit/6a2ca186be578893fb4ddbebe1050070f3d126b7))
* **cli:** scope session binding verification to the queried session ([ef0aec1](https://github.com/dcc-mcp/agent-buddy/commit/ef0aec17e33593b09d83dd1ef4b1bbc88b64ce36))
* **cli:** verify CUA session binding from daemon state and reject out-of-range pid ([e073e47](https://github.com/dcc-mcp/agent-buddy/commit/e073e47240da8eb0e2b1b9007e2f6184b2853058))
* compare restart hint against the executable a restart launches ([c61d904](https://github.com/dcc-mcp/agent-buddy/commit/c61d9041fe7625ea707d23b5e91d93a90cdb7b1d))
* **daemon:** enforce single highest-version companion and automatic eviction ([16dbd10](https://github.com/dcc-mcp/agent-buddy/commit/16dbd103af8d9f5bb57412de3b2e3a060b7039ad))
* **daemon:** enforce single highest-version companion and automatic eviction ([1f66563](https://github.com/dcc-mcp/agent-buddy/commit/1f665637028466b60a3f6c807c62fe98d9d147c3))
* distinguish pending verification from active work ([1579d2e](https://github.com/dcc-mcp/agent-buddy/commit/1579d2e771dbde08263fe612a28c8da2ef5b1313))
* isolate actor ownership and recover presentation state ([890a2d2](https://github.com/dcc-mcp/agent-buddy/commit/890a2d2455c1b220850793daba3b22dc497dab2d))
* **js:** read expected pack version from package.json ([8fdbd2f](https://github.com/dcc-mcp/agent-buddy/commit/8fdbd2f143f3bddbd11264e0a333fb403b77f227))
* keep passive feedback on the attached window rim ([057a9cb](https://github.com/dcc-mcp/agent-buddy/commit/057a9cb72b90e3a8a2d778390f77fd282f76fed2))
* label current companion activity and results ([351a64b](https://github.com/dcc-mcp/agent-buddy/commit/351a64bdc1b4355a6c4d8e94f88f3d89ae873784))
* match CUA target binding when daemon omits app name ([b7496d2](https://github.com/dcc-mcp/agent-buddy/commit/b7496d2000539e132f3855178bb17df4937f9b88))
* match CUA target binding when daemon omits app name ([1b0aecb](https://github.com/dcc-mcp/agent-buddy/commit/1b0aecb88a1957ca728b5e86e962b5b9bd3bc619))
* negotiate actor ownership before emitting ([9f9d81f](https://github.com/dcc-mcp/agent-buddy/commit/9f9d81f486b9a072f6255964060557590ed5a4dc))
* **overlay:** preserve queued clears across capture yield ([361a168](https://github.com/dcc-mcp/agent-buddy/commit/361a168bb1ec45ef67d75412c1692235fb8646e2))
* present painted Buddy regions in compact native windows ([4179c8d](https://github.com/dcc-mcp/agent-buddy/commit/4179c8db6699d8e61046663c60bada3e3eb19da3))
* prioritize active input over idle presentation ([69969c5](https://github.com/dcc-mcp/agent-buddy/commit/69969c50e6089647651a68e83171c42fd91f646e))
* release the Unix desktop lease before closing its handle ([afa6563](https://github.com/dcc-mcp/agent-buddy/commit/afa6563104ca7b8714c0fe96ec14845d1b82d664))
* **release:** publish canonical dcc-buddy component contract ([#44](https://github.com/dcc-mcp/agent-buddy/issues/44)) ([cc24ce8](https://github.com/dcc-mcp/agent-buddy/commit/cc24ce80d9e450919f6faa48c1891e79df2de0c3))
* **renderer:** expire arrival notices and preserve companion lifecycle ([5714245](https://github.com/dcc-mcp/agent-buddy/commit/57142458fe7f9221b3c6b8d223cdff8344c614cd))
* **renderer:** replan on child reveal and preserve terminal ops in compaction ([5460376](https://github.com/dcc-mcp/agent-buddy/commit/546037625e2b624ffebf014badd06c01d8a7e71e))
* **renderer:** resolve main window HWND from bound PID when HWND is absent or stale ([#25](https://github.com/dcc-mcp/agent-buddy/issues/25)) ([de9b1aa](https://github.com/dcc-mcp/agent-buddy/commit/de9b1aa68173bb30e799546e1c6f39f4cde30553))
* resolve confirmed re-review findings for cue aim, cues and render state ([60f90ab](https://github.com/dcc-mcp/agent-buddy/commit/60f90ab97b05bc58205e5df84005b843ae247930))
* retain leased specialists at stable window rim stations ([4e77db7](https://github.com/dcc-mcp/agent-buddy/commit/4e77db71667289b7a8e9bdfab8d2f10a802b42ee))
* retain window companions and clarify native feedback ([bfa8a18](https://github.com/dcc-mcp/agent-buddy/commit/bfa8a185e401a9e4b6e61ff9badf2f9b49202b24))
* share one desktop companion and perch on the window rim ([f479d37](https://github.com/dcc-mcp/agent-buddy/commit/f479d37c3e86af28a52fef8ddf0834ccdf97ff7e))
* simplify cue-only session retention predicate for clippy ([8bdd591](https://github.com/dcc-mcp/agent-buddy/commit/8bdd5912497a351c792f8a8bff4e75648537045a))
* stabilize discovery test and finalize cue aim space contract ([f4ae291](https://github.com/dcc-mcp/agent-buddy/commit/f4ae2919d569883d3879cfb11da34e285f18e409))
* use aim-window DPI and gate love eyes on pet gestures ([9526350](https://github.com/dcc-mcp/agent-buddy/commit/9526350ac5b3ccacff0489c6d92e816e3a8cdf97))


### Performance Improvements

* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([0faf4df](https://github.com/dcc-mcp/agent-buddy/commit/0faf4df2b6f7a9703ef44327dfd762c67610354f))
* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([7f2eb79](https://github.com/dcc-mcp/agent-buddy/commit/7f2eb79ce372e632ac2ac21e64bd828b22109340))


### Documentation

* make official dccmcp CLI the standard install path ([#42](https://github.com/dcc-mcp/agent-buddy/issues/42)) ([c11aa53](https://github.com/dcc-mcp/agent-buddy/commit/c11aa53e03233406eb1a1744a0c071428dc0e8ac))
* **rfc:** add RFC-0003 virtual stage animations aligned with Studio 0.2.0-rc.1 ([#27](https://github.com/dcc-mcp/agent-buddy/issues/27)) ([6f25f30](https://github.com/dcc-mcp/agent-buddy/commit/6f25f3006ef2de21e79326d2cd8ee70322de2a0b))

## [0.3.6](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.5...v0.3.6) (2026-12-14)


### Features

* add connection-owned sync emission ([5da8cd3](https://github.com/dcc-mcp/agent-buddy/commit/5da8cd3de22ab2bedff919db19a17e0b89a23c12))
* anchor tool companions outside native windows ([1c46d8c](https://github.com/dcc-mcp/agent-buddy/commit/1c46d8c0154730cf6d18e86e89a3a1fdc1c8abf1))
* animate contextual rest and single capture sweeps ([498c695](https://github.com/dcc-mcp/agent-buddy/commit/498c6955b362053b0dcd1235ff675169463aed99))
* animate DCC Buddy portraits and typed tool activity ([8fc8144](https://github.com/dcc-mcp/agent-buddy/commit/8fc8144bb30a6923f81536efe5e5edd71e1a75fc))
* animate DCC Buddy portraits and typed tool activity ([5d0bc57](https://github.com/dcc-mcp/agent-buddy/commit/5d0bc57c6cc3babad8214fd87d341bb6582af2bd))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([491b693](https://github.com/dcc-mcp/agent-buddy/commit/491b693dbd755ab52d149a503cd284a4c1241a51))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([44134f7](https://github.com/dcc-mcp/agent-buddy/commit/44134f7cf0ff7a26e754f50863baf63d806dfe87))
* **cli:** document emit enums and expose CUA session binding ([adf7f21](https://github.com/dcc-mcp/agent-buddy/commit/adf7f21bb6b4ded68dc444ca72129feb53bf16b1))
* companion expressions, work-semantic gestures, facing, open skins and demo tooling ([881c014](https://github.com/dcc-mcp/agent-buddy/commit/881c0141f0feefc5e847fec1e43ffc2ee80fa708))
* companion expressions, work-semantic gestures, facing/aim, open skins, demo tooling ([2fda66a](https://github.com/dcc-mcp/agent-buddy/commit/2fda66a984e3108090a3fba397127f963831de02))
* pass dispatched agent identity to DCC workers ([b135b94](https://github.com/dcc-mcp/agent-buddy/commit/b135b94a927531ff6c664070b0362d558c82ebf0))
* scope native actor work to its IPC connection ([4204206](https://github.com/dcc-mcp/agent-buddy/commit/42042063d32da9af69f3f4ffbb28f880b769d429))
* ship studio companions and character motion presets ([221828e](https://github.com/dcc-mcp/agent-buddy/commit/221828e586ba984a2ddfac3217d78b8498967457))
* ship studio companions and character motion presets ([049de46](https://github.com/dcc-mcp/agent-buddy/commit/049de46ff7c30bd4070b2f658629e42d0b8fb1ad))
* show when the daemon needs a restart ([76ebca7](https://github.com/dcc-mcp/agent-buddy/commit/76ebca7d16b56d4639954738ac46ca399af812e1))
* show when the daemon needs a restart ([424d31a](https://github.com/dcc-mcp/agent-buddy/commit/424d31ac184f925be28ab06cf60a3dd4ce74a1c0))
* **update:** add dcc-mcp-update-policy/v1 async self-update and paired skill sync ([#33](https://github.com/dcc-mcp/agent-buddy/issues/33)) ([41578e3](https://github.com/dcc-mcp/agent-buddy/commit/41578e340217238fdf2e67223b0412db1b53f633))


### Bug Fixes

* address re-review cues for aim resolution, beam clipping and cue timing ([c1b649c](https://github.com/dcc-mcp/agent-buddy/commit/c1b649c9efad89e9f972bf9f381c006928cb91ed))
* avoid active input visuals while waiting ([fe2f75a](https://github.com/dcc-mcp/agent-buddy/commit/fe2f75a5ce23ca270312afaec93dd2ef6231955e))
* carry cue aim coordinate space independently of body placement ([c941248](https://github.com/dcc-mcp/agent-buddy/commit/c9412488f12c3f308382cc87b7baf9df739bd15d))
* **ci:** build Agent Buddy release drafts from their verified commit ([2ddd427](https://github.com/dcc-mcp/agent-buddy/commit/2ddd4270df2bc0f0b142d7bb85f7b19b4b6e6b98))
* **ci:** build releases from the verified draft commit ([8fbbac9](https://github.com/dcc-mcp/agent-buddy/commit/8fbbac9c0f9cc5a04f1c3d19da7de5196a3e601f))
* **ci:** serialize Agent Buddy release and recovery workflows ([f8a3dcc](https://github.com/dcc-mcp/agent-buddy/commit/f8a3dccbcd412c18c9d82b7aae8287b66153273a))
* **ci:** validate the complete asset inventory before registry writes ([be454ed](https://github.com/dcc-mcp/agent-buddy/commit/be454ed3827eb037abea90c855a10fd49c8f7a7f))
* **cli:** discover live companion endpoint for ensure and status ([63b6459](https://github.com/dcc-mcp/agent-buddy/commit/63b64597f40e31e2e9f4f539c14b136a617e2b34))
* **cli:** discover live companion endpoint for ensure and status ([c3096af](https://github.com/dcc-mcp/agent-buddy/commit/c3096af52911f1b800543442b3ef221419b02ba1))
* **cli:** keep explicit endpoint authoritative for ensure/status ([9449eb8](https://github.com/dcc-mcp/agent-buddy/commit/9449eb83bae315dd94d99f4202c775cccceb970e))
* **cli:** lock endpoints configured via environment variables ([6a2ca18](https://github.com/dcc-mcp/agent-buddy/commit/6a2ca186be578893fb4ddbebe1050070f3d126b7))
* **cli:** scope session binding verification to the queried session ([ef0aec1](https://github.com/dcc-mcp/agent-buddy/commit/ef0aec17e33593b09d83dd1ef4b1bbc88b64ce36))
* **cli:** verify CUA session binding from daemon state and reject out-of-range pid ([e073e47](https://github.com/dcc-mcp/agent-buddy/commit/e073e47240da8eb0e2b1b9007e2f6184b2853058))
* compare restart hint against the executable a restart launches ([c61d904](https://github.com/dcc-mcp/agent-buddy/commit/c61d9041fe7625ea707d23b5e91d93a90cdb7b1d))
* **daemon:** enforce single highest-version companion and automatic eviction ([16dbd10](https://github.com/dcc-mcp/agent-buddy/commit/16dbd103af8d9f5bb57412de3b2e3a060b7039ad))
* **daemon:** enforce single highest-version companion and automatic eviction ([1f66563](https://github.com/dcc-mcp/agent-buddy/commit/1f665637028466b60a3f6c807c62fe98d9d147c3))
* distinguish pending verification from active work ([1579d2e](https://github.com/dcc-mcp/agent-buddy/commit/1579d2e771dbde08263fe612a28c8da2ef5b1313))
* isolate actor ownership and recover presentation state ([890a2d2](https://github.com/dcc-mcp/agent-buddy/commit/890a2d2455c1b220850793daba3b22dc497dab2d))
* **js:** read expected pack version from package.json ([8fdbd2f](https://github.com/dcc-mcp/agent-buddy/commit/8fdbd2f143f3bddbd11264e0a333fb403b77f227))
* keep passive feedback on the attached window rim ([057a9cb](https://github.com/dcc-mcp/agent-buddy/commit/057a9cb72b90e3a8a2d778390f77fd282f76fed2))
* label current companion activity and results ([351a64b](https://github.com/dcc-mcp/agent-buddy/commit/351a64bdc1b4355a6c4d8e94f88f3d89ae873784))
* match CUA target binding when daemon omits app name ([b7496d2](https://github.com/dcc-mcp/agent-buddy/commit/b7496d2000539e132f3855178bb17df4937f9b88))
* match CUA target binding when daemon omits app name ([1b0aecb](https://github.com/dcc-mcp/agent-buddy/commit/1b0aecb88a1957ca728b5e86e962b5b9bd3bc619))
* negotiate actor ownership before emitting ([9f9d81f](https://github.com/dcc-mcp/agent-buddy/commit/9f9d81f486b9a072f6255964060557590ed5a4dc))
* **overlay:** preserve queued clears across capture yield ([361a168](https://github.com/dcc-mcp/agent-buddy/commit/361a168bb1ec45ef67d75412c1692235fb8646e2))
* present painted Buddy regions in compact native windows ([4179c8d](https://github.com/dcc-mcp/agent-buddy/commit/4179c8db6699d8e61046663c60bada3e3eb19da3))
* prioritize active input over idle presentation ([69969c5](https://github.com/dcc-mcp/agent-buddy/commit/69969c50e6089647651a68e83171c42fd91f646e))
* release the Unix desktop lease before closing its handle ([afa6563](https://github.com/dcc-mcp/agent-buddy/commit/afa6563104ca7b8714c0fe96ec14845d1b82d664))
* **release:** publish canonical dcc-buddy component contract ([#44](https://github.com/dcc-mcp/agent-buddy/issues/44)) ([cc24ce8](https://github.com/dcc-mcp/agent-buddy/commit/cc24ce80d9e450919f6faa48c1891e79df2de0c3))
* **renderer:** expire arrival notices and preserve companion lifecycle ([5714245](https://github.com/dcc-mcp/agent-buddy/commit/57142458fe7f9221b3c6b8d223cdff8344c614cd))
* **renderer:** replan on child reveal and preserve terminal ops in compaction ([5460376](https://github.com/dcc-mcp/agent-buddy/commit/546037625e2b624ffebf014badd06c01d8a7e71e))
* **renderer:** resolve main window HWND from bound PID when HWND is absent or stale ([#25](https://github.com/dcc-mcp/agent-buddy/issues/25)) ([de9b1aa](https://github.com/dcc-mcp/agent-buddy/commit/de9b1aa68173bb30e799546e1c6f39f4cde30553))
* resolve confirmed re-review findings for cue aim, cues and render state ([60f90ab](https://github.com/dcc-mcp/agent-buddy/commit/60f90ab97b05bc58205e5df84005b843ae247930))
* retain leased specialists at stable window rim stations ([4e77db7](https://github.com/dcc-mcp/agent-buddy/commit/4e77db71667289b7a8e9bdfab8d2f10a802b42ee))
* retain window companions and clarify native feedback ([bfa8a18](https://github.com/dcc-mcp/agent-buddy/commit/bfa8a185e401a9e4b6e61ff9badf2f9b49202b24))
* share one desktop companion and perch on the window rim ([f479d37](https://github.com/dcc-mcp/agent-buddy/commit/f479d37c3e86af28a52fef8ddf0834ccdf97ff7e))
* simplify cue-only session retention predicate for clippy ([8bdd591](https://github.com/dcc-mcp/agent-buddy/commit/8bdd5912497a351c792f8a8bff4e75648537045a))
* stabilize discovery test and finalize cue aim space contract ([f4ae291](https://github.com/dcc-mcp/agent-buddy/commit/f4ae2919d569883d3879cfb11da34e285f18e409))
* use aim-window DPI and gate love eyes on pet gestures ([9526350](https://github.com/dcc-mcp/agent-buddy/commit/9526350ac5b3ccacff0489c6d92e816e3a8cdf97))


### Performance Improvements

* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([0faf4df](https://github.com/dcc-mcp/agent-buddy/commit/0faf4df2b6f7a9703ef44327dfd762c67610354f))
* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([7f2eb79](https://github.com/dcc-mcp/agent-buddy/commit/7f2eb79ce372e632ac2ac21e64bd828b22109340))


### Documentation

* make official dccmcp CLI the standard install path ([#42](https://github.com/dcc-mcp/agent-buddy/issues/42)) ([c11aa53](https://github.com/dcc-mcp/agent-buddy/commit/c11aa53e03233406eb1a1744a0c071428dc0e8ac))
* **rfc:** add RFC-0003 virtual stage animations aligned with Studio 0.2.0-rc.1 ([#27](https://github.com/dcc-mcp/agent-buddy/issues/27)) ([6f25f30](https://github.com/dcc-mcp/agent-buddy/commit/6f25f3006ef2de21e79326d2cd8ee70322de2a0b))

## [0.3.5](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.4...v0.3.5) (2026-12-14)


### Features

* add connection-owned sync emission ([5da8cd3](https://github.com/dcc-mcp/agent-buddy/commit/5da8cd3de22ab2bedff919db19a17e0b89a23c12))
* anchor tool companions outside native windows ([1c46d8c](https://github.com/dcc-mcp/agent-buddy/commit/1c46d8c0154730cf6d18e86e89a3a1fdc1c8abf1))
* animate contextual rest and single capture sweeps ([498c695](https://github.com/dcc-mcp/agent-buddy/commit/498c6955b362053b0dcd1235ff675169463aed99))
* animate DCC Buddy portraits and typed tool activity ([8fc8144](https://github.com/dcc-mcp/agent-buddy/commit/8fc8144bb30a6923f81536efe5e5edd71e1a75fc))
* animate DCC Buddy portraits and typed tool activity ([5d0bc57](https://github.com/dcc-mcp/agent-buddy/commit/5d0bc57c6cc3babad8214fd87d341bb6582af2bd))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([491b693](https://github.com/dcc-mcp/agent-buddy/commit/491b693dbd755ab52d149a503cd284a4c1241a51))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([44134f7](https://github.com/dcc-mcp/agent-buddy/commit/44134f7cf0ff7a26e754f50863baf63d806dfe87))
* **cli:** document emit enums and expose CUA session binding ([adf7f21](https://github.com/dcc-mcp/agent-buddy/commit/adf7f21bb6b4ded68dc444ca72129feb53bf16b1))
* companion expressions, work-semantic gestures, facing, open skins and demo tooling ([881c014](https://github.com/dcc-mcp/agent-buddy/commit/881c0141f0feefc5e847fec1e43ffc2ee80fa708))
* companion expressions, work-semantic gestures, facing/aim, open skins, demo tooling ([2fda66a](https://github.com/dcc-mcp/agent-buddy/commit/2fda66a984e3108090a3fba397127f963831de02))
* pass dispatched agent identity to DCC workers ([b135b94](https://github.com/dcc-mcp/agent-buddy/commit/b135b94a927531ff6c664070b0362d558c82ebf0))
* scope native actor work to its IPC connection ([4204206](https://github.com/dcc-mcp/agent-buddy/commit/42042063d32da9af69f3f4ffbb28f880b769d429))
* ship studio companions and character motion presets ([221828e](https://github.com/dcc-mcp/agent-buddy/commit/221828e586ba984a2ddfac3217d78b8498967457))
* ship studio companions and character motion presets ([049de46](https://github.com/dcc-mcp/agent-buddy/commit/049de46ff7c30bd4070b2f658629e42d0b8fb1ad))
* show when the daemon needs a restart ([76ebca7](https://github.com/dcc-mcp/agent-buddy/commit/76ebca7d16b56d4639954738ac46ca399af812e1))
* show when the daemon needs a restart ([424d31a](https://github.com/dcc-mcp/agent-buddy/commit/424d31ac184f925be28ab06cf60a3dd4ce74a1c0))
* **update:** add dcc-mcp-update-policy/v1 async self-update and paired skill sync ([#33](https://github.com/dcc-mcp/agent-buddy/issues/33)) ([41578e3](https://github.com/dcc-mcp/agent-buddy/commit/41578e340217238fdf2e67223b0412db1b53f633))


### Bug Fixes

* address re-review cues for aim resolution, beam clipping and cue timing ([c1b649c](https://github.com/dcc-mcp/agent-buddy/commit/c1b649c9efad89e9f972bf9f381c006928cb91ed))
* avoid active input visuals while waiting ([fe2f75a](https://github.com/dcc-mcp/agent-buddy/commit/fe2f75a5ce23ca270312afaec93dd2ef6231955e))
* carry cue aim coordinate space independently of body placement ([c941248](https://github.com/dcc-mcp/agent-buddy/commit/c9412488f12c3f308382cc87b7baf9df739bd15d))
* **ci:** build Agent Buddy release drafts from their verified commit ([2ddd427](https://github.com/dcc-mcp/agent-buddy/commit/2ddd4270df2bc0f0b142d7bb85f7b19b4b6e6b98))
* **ci:** build releases from the verified draft commit ([8fbbac9](https://github.com/dcc-mcp/agent-buddy/commit/8fbbac9c0f9cc5a04f1c3d19da7de5196a3e601f))
* **ci:** serialize Agent Buddy release and recovery workflows ([f8a3dcc](https://github.com/dcc-mcp/agent-buddy/commit/f8a3dccbcd412c18c9d82b7aae8287b66153273a))
* **ci:** validate the complete asset inventory before registry writes ([be454ed](https://github.com/dcc-mcp/agent-buddy/commit/be454ed3827eb037abea90c855a10fd49c8f7a7f))
* **cli:** discover live companion endpoint for ensure and status ([63b6459](https://github.com/dcc-mcp/agent-buddy/commit/63b64597f40e31e2e9f4f539c14b136a617e2b34))
* **cli:** discover live companion endpoint for ensure and status ([c3096af](https://github.com/dcc-mcp/agent-buddy/commit/c3096af52911f1b800543442b3ef221419b02ba1))
* **cli:** keep explicit endpoint authoritative for ensure/status ([9449eb8](https://github.com/dcc-mcp/agent-buddy/commit/9449eb83bae315dd94d99f4202c775cccceb970e))
* **cli:** lock endpoints configured via environment variables ([6a2ca18](https://github.com/dcc-mcp/agent-buddy/commit/6a2ca186be578893fb4ddbebe1050070f3d126b7))
* **cli:** scope session binding verification to the queried session ([ef0aec1](https://github.com/dcc-mcp/agent-buddy/commit/ef0aec17e33593b09d83dd1ef4b1bbc88b64ce36))
* **cli:** verify CUA session binding from daemon state and reject out-of-range pid ([e073e47](https://github.com/dcc-mcp/agent-buddy/commit/e073e47240da8eb0e2b1b9007e2f6184b2853058))
* compare restart hint against the executable a restart launches ([c61d904](https://github.com/dcc-mcp/agent-buddy/commit/c61d9041fe7625ea707d23b5e91d93a90cdb7b1d))
* **daemon:** enforce single highest-version companion and automatic eviction ([16dbd10](https://github.com/dcc-mcp/agent-buddy/commit/16dbd103af8d9f5bb57412de3b2e3a060b7039ad))
* **daemon:** enforce single highest-version companion and automatic eviction ([1f66563](https://github.com/dcc-mcp/agent-buddy/commit/1f665637028466b60a3f6c807c62fe98d9d147c3))
* distinguish pending verification from active work ([1579d2e](https://github.com/dcc-mcp/agent-buddy/commit/1579d2e771dbde08263fe612a28c8da2ef5b1313))
* isolate actor ownership and recover presentation state ([890a2d2](https://github.com/dcc-mcp/agent-buddy/commit/890a2d2455c1b220850793daba3b22dc497dab2d))
* **js:** read expected pack version from package.json ([8fdbd2f](https://github.com/dcc-mcp/agent-buddy/commit/8fdbd2f143f3bddbd11264e0a333fb403b77f227))
* keep passive feedback on the attached window rim ([057a9cb](https://github.com/dcc-mcp/agent-buddy/commit/057a9cb72b90e3a8a2d778390f77fd282f76fed2))
* label current companion activity and results ([351a64b](https://github.com/dcc-mcp/agent-buddy/commit/351a64bdc1b4355a6c4d8e94f88f3d89ae873784))
* match CUA target binding when daemon omits app name ([b7496d2](https://github.com/dcc-mcp/agent-buddy/commit/b7496d2000539e132f3855178bb17df4937f9b88))
* match CUA target binding when daemon omits app name ([1b0aecb](https://github.com/dcc-mcp/agent-buddy/commit/1b0aecb88a1957ca728b5e86e962b5b9bd3bc619))
* negotiate actor ownership before emitting ([9f9d81f](https://github.com/dcc-mcp/agent-buddy/commit/9f9d81f486b9a072f6255964060557590ed5a4dc))
* **overlay:** preserve queued clears across capture yield ([361a168](https://github.com/dcc-mcp/agent-buddy/commit/361a168bb1ec45ef67d75412c1692235fb8646e2))
* present painted Buddy regions in compact native windows ([4179c8d](https://github.com/dcc-mcp/agent-buddy/commit/4179c8db6699d8e61046663c60bada3e3eb19da3))
* prioritize active input over idle presentation ([69969c5](https://github.com/dcc-mcp/agent-buddy/commit/69969c50e6089647651a68e83171c42fd91f646e))
* release the Unix desktop lease before closing its handle ([afa6563](https://github.com/dcc-mcp/agent-buddy/commit/afa6563104ca7b8714c0fe96ec14845d1b82d664))
* **release:** publish canonical dcc-buddy component contract ([#44](https://github.com/dcc-mcp/agent-buddy/issues/44)) ([cc24ce8](https://github.com/dcc-mcp/agent-buddy/commit/cc24ce80d9e450919f6faa48c1891e79df2de0c3))
* **renderer:** expire arrival notices and preserve companion lifecycle ([5714245](https://github.com/dcc-mcp/agent-buddy/commit/57142458fe7f9221b3c6b8d223cdff8344c614cd))
* **renderer:** replan on child reveal and preserve terminal ops in compaction ([5460376](https://github.com/dcc-mcp/agent-buddy/commit/546037625e2b624ffebf014badd06c01d8a7e71e))
* **renderer:** resolve main window HWND from bound PID when HWND is absent or stale ([#25](https://github.com/dcc-mcp/agent-buddy/issues/25)) ([de9b1aa](https://github.com/dcc-mcp/agent-buddy/commit/de9b1aa68173bb30e799546e1c6f39f4cde30553))
* resolve confirmed re-review findings for cue aim, cues and render state ([60f90ab](https://github.com/dcc-mcp/agent-buddy/commit/60f90ab97b05bc58205e5df84005b843ae247930))
* retain leased specialists at stable window rim stations ([4e77db7](https://github.com/dcc-mcp/agent-buddy/commit/4e77db71667289b7a8e9bdfab8d2f10a802b42ee))
* retain window companions and clarify native feedback ([bfa8a18](https://github.com/dcc-mcp/agent-buddy/commit/bfa8a185e401a9e4b6e61ff9badf2f9b49202b24))
* share one desktop companion and perch on the window rim ([f479d37](https://github.com/dcc-mcp/agent-buddy/commit/f479d37c3e86af28a52fef8ddf0834ccdf97ff7e))
* simplify cue-only session retention predicate for clippy ([8bdd591](https://github.com/dcc-mcp/agent-buddy/commit/8bdd5912497a351c792f8a8bff4e75648537045a))
* stabilize discovery test and finalize cue aim space contract ([f4ae291](https://github.com/dcc-mcp/agent-buddy/commit/f4ae2919d569883d3879cfb11da34e285f18e409))
* use aim-window DPI and gate love eyes on pet gestures ([9526350](https://github.com/dcc-mcp/agent-buddy/commit/9526350ac5b3ccacff0489c6d92e816e3a8cdf97))


### Performance Improvements

* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([0faf4df](https://github.com/dcc-mcp/agent-buddy/commit/0faf4df2b6f7a9703ef44327dfd762c67610354f))
* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([7f2eb79](https://github.com/dcc-mcp/agent-buddy/commit/7f2eb79ce372e632ac2ac21e64bd828b22109340))


### Documentation

* make official dccmcp CLI the standard install path ([#42](https://github.com/dcc-mcp/agent-buddy/issues/42)) ([c11aa53](https://github.com/dcc-mcp/agent-buddy/commit/c11aa53e03233406eb1a1744a0c071428dc0e8ac))
* **rfc:** add RFC-0003 virtual stage animations aligned with Studio 0.2.0-rc.1 ([#27](https://github.com/dcc-mcp/agent-buddy/issues/27)) ([6f25f30](https://github.com/dcc-mcp/agent-buddy/commit/6f25f3006ef2de21e79326d2cd8ee70322de2a0b))

## [0.3.4](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.3...v0.3.4) (2026-12-14)


### Features

* add connection-owned sync emission ([5da8cd3](https://github.com/dcc-mcp/agent-buddy/commit/5da8cd3de22ab2bedff919db19a17e0b89a23c12))
* anchor tool companions outside native windows ([1c46d8c](https://github.com/dcc-mcp/agent-buddy/commit/1c46d8c0154730cf6d18e86e89a3a1fdc1c8abf1))
* animate contextual rest and single capture sweeps ([498c695](https://github.com/dcc-mcp/agent-buddy/commit/498c6955b362053b0dcd1235ff675169463aed99))
* animate DCC Buddy portraits and typed tool activity ([8fc8144](https://github.com/dcc-mcp/agent-buddy/commit/8fc8144bb30a6923f81536efe5e5edd71e1a75fc))
* animate DCC Buddy portraits and typed tool activity ([5d0bc57](https://github.com/dcc-mcp/agent-buddy/commit/5d0bc57c6cc3babad8214fd87d341bb6582af2bd))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([491b693](https://github.com/dcc-mcp/agent-buddy/commit/491b693dbd755ab52d149a503cd284a4c1241a51))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([44134f7](https://github.com/dcc-mcp/agent-buddy/commit/44134f7cf0ff7a26e754f50863baf63d806dfe87))
* **cli:** document emit enums and expose CUA session binding ([adf7f21](https://github.com/dcc-mcp/agent-buddy/commit/adf7f21bb6b4ded68dc444ca72129feb53bf16b1))
* companion expressions, work-semantic gestures, facing, open skins and demo tooling ([881c014](https://github.com/dcc-mcp/agent-buddy/commit/881c0141f0feefc5e847fec1e43ffc2ee80fa708))
* companion expressions, work-semantic gestures, facing/aim, open skins, demo tooling ([2fda66a](https://github.com/dcc-mcp/agent-buddy/commit/2fda66a984e3108090a3fba397127f963831de02))
* pass dispatched agent identity to DCC workers ([b135b94](https://github.com/dcc-mcp/agent-buddy/commit/b135b94a927531ff6c664070b0362d558c82ebf0))
* scope native actor work to its IPC connection ([4204206](https://github.com/dcc-mcp/agent-buddy/commit/42042063d32da9af69f3f4ffbb28f880b769d429))
* ship studio companions and character motion presets ([221828e](https://github.com/dcc-mcp/agent-buddy/commit/221828e586ba984a2ddfac3217d78b8498967457))
* ship studio companions and character motion presets ([049de46](https://github.com/dcc-mcp/agent-buddy/commit/049de46ff7c30bd4070b2f658629e42d0b8fb1ad))
* show when the daemon needs a restart ([76ebca7](https://github.com/dcc-mcp/agent-buddy/commit/76ebca7d16b56d4639954738ac46ca399af812e1))
* show when the daemon needs a restart ([424d31a](https://github.com/dcc-mcp/agent-buddy/commit/424d31ac184f925be28ab06cf60a3dd4ce74a1c0))
* **update:** add dcc-mcp-update-policy/v1 async self-update and paired skill sync ([#33](https://github.com/dcc-mcp/agent-buddy/issues/33)) ([41578e3](https://github.com/dcc-mcp/agent-buddy/commit/41578e340217238fdf2e67223b0412db1b53f633))


### Bug Fixes

* address re-review cues for aim resolution, beam clipping and cue timing ([c1b649c](https://github.com/dcc-mcp/agent-buddy/commit/c1b649c9efad89e9f972bf9f381c006928cb91ed))
* avoid active input visuals while waiting ([fe2f75a](https://github.com/dcc-mcp/agent-buddy/commit/fe2f75a5ce23ca270312afaec93dd2ef6231955e))
* carry cue aim coordinate space independently of body placement ([c941248](https://github.com/dcc-mcp/agent-buddy/commit/c9412488f12c3f308382cc87b7baf9df739bd15d))
* **ci:** build Agent Buddy release drafts from their verified commit ([2ddd427](https://github.com/dcc-mcp/agent-buddy/commit/2ddd4270df2bc0f0b142d7bb85f7b19b4b6e6b98))
* **ci:** build releases from the verified draft commit ([8fbbac9](https://github.com/dcc-mcp/agent-buddy/commit/8fbbac9c0f9cc5a04f1c3d19da7de5196a3e601f))
* **ci:** serialize Agent Buddy release and recovery workflows ([f8a3dcc](https://github.com/dcc-mcp/agent-buddy/commit/f8a3dccbcd412c18c9d82b7aae8287b66153273a))
* **ci:** validate the complete asset inventory before registry writes ([be454ed](https://github.com/dcc-mcp/agent-buddy/commit/be454ed3827eb037abea90c855a10fd49c8f7a7f))
* **cli:** discover live companion endpoint for ensure and status ([63b6459](https://github.com/dcc-mcp/agent-buddy/commit/63b64597f40e31e2e9f4f539c14b136a617e2b34))
* **cli:** discover live companion endpoint for ensure and status ([c3096af](https://github.com/dcc-mcp/agent-buddy/commit/c3096af52911f1b800543442b3ef221419b02ba1))
* **cli:** keep explicit endpoint authoritative for ensure/status ([9449eb8](https://github.com/dcc-mcp/agent-buddy/commit/9449eb83bae315dd94d99f4202c775cccceb970e))
* **cli:** lock endpoints configured via environment variables ([6a2ca18](https://github.com/dcc-mcp/agent-buddy/commit/6a2ca186be578893fb4ddbebe1050070f3d126b7))
* **cli:** scope session binding verification to the queried session ([ef0aec1](https://github.com/dcc-mcp/agent-buddy/commit/ef0aec17e33593b09d83dd1ef4b1bbc88b64ce36))
* **cli:** verify CUA session binding from daemon state and reject out-of-range pid ([e073e47](https://github.com/dcc-mcp/agent-buddy/commit/e073e47240da8eb0e2b1b9007e2f6184b2853058))
* compare restart hint against the executable a restart launches ([c61d904](https://github.com/dcc-mcp/agent-buddy/commit/c61d9041fe7625ea707d23b5e91d93a90cdb7b1d))
* **daemon:** enforce single highest-version companion and automatic eviction ([16dbd10](https://github.com/dcc-mcp/agent-buddy/commit/16dbd103af8d9f5bb57412de3b2e3a060b7039ad))
* **daemon:** enforce single highest-version companion and automatic eviction ([1f66563](https://github.com/dcc-mcp/agent-buddy/commit/1f665637028466b60a3f6c807c62fe98d9d147c3))
* distinguish pending verification from active work ([1579d2e](https://github.com/dcc-mcp/agent-buddy/commit/1579d2e771dbde08263fe612a28c8da2ef5b1313))
* isolate actor ownership and recover presentation state ([890a2d2](https://github.com/dcc-mcp/agent-buddy/commit/890a2d2455c1b220850793daba3b22dc497dab2d))
* **js:** read expected pack version from package.json ([8fdbd2f](https://github.com/dcc-mcp/agent-buddy/commit/8fdbd2f143f3bddbd11264e0a333fb403b77f227))
* keep passive feedback on the attached window rim ([057a9cb](https://github.com/dcc-mcp/agent-buddy/commit/057a9cb72b90e3a8a2d778390f77fd282f76fed2))
* label current companion activity and results ([351a64b](https://github.com/dcc-mcp/agent-buddy/commit/351a64bdc1b4355a6c4d8e94f88f3d89ae873784))
* match CUA target binding when daemon omits app name ([b7496d2](https://github.com/dcc-mcp/agent-buddy/commit/b7496d2000539e132f3855178bb17df4937f9b88))
* match CUA target binding when daemon omits app name ([1b0aecb](https://github.com/dcc-mcp/agent-buddy/commit/1b0aecb88a1957ca728b5e86e962b5b9bd3bc619))
* negotiate actor ownership before emitting ([9f9d81f](https://github.com/dcc-mcp/agent-buddy/commit/9f9d81f486b9a072f6255964060557590ed5a4dc))
* **overlay:** preserve queued clears across capture yield ([361a168](https://github.com/dcc-mcp/agent-buddy/commit/361a168bb1ec45ef67d75412c1692235fb8646e2))
* present painted Buddy regions in compact native windows ([4179c8d](https://github.com/dcc-mcp/agent-buddy/commit/4179c8db6699d8e61046663c60bada3e3eb19da3))
* prioritize active input over idle presentation ([69969c5](https://github.com/dcc-mcp/agent-buddy/commit/69969c50e6089647651a68e83171c42fd91f646e))
* release the Unix desktop lease before closing its handle ([afa6563](https://github.com/dcc-mcp/agent-buddy/commit/afa6563104ca7b8714c0fe96ec14845d1b82d664))
* **renderer:** expire arrival notices and preserve companion lifecycle ([5714245](https://github.com/dcc-mcp/agent-buddy/commit/57142458fe7f9221b3c6b8d223cdff8344c614cd))
* **renderer:** replan on child reveal and preserve terminal ops in compaction ([5460376](https://github.com/dcc-mcp/agent-buddy/commit/546037625e2b624ffebf014badd06c01d8a7e71e))
* **renderer:** resolve main window HWND from bound PID when HWND is absent or stale ([#25](https://github.com/dcc-mcp/agent-buddy/issues/25)) ([de9b1aa](https://github.com/dcc-mcp/agent-buddy/commit/de9b1aa68173bb30e799546e1c6f39f4cde30553))
* resolve confirmed re-review findings for cue aim, cues and render state ([60f90ab](https://github.com/dcc-mcp/agent-buddy/commit/60f90ab97b05bc58205e5df84005b843ae247930))
* retain leased specialists at stable window rim stations ([4e77db7](https://github.com/dcc-mcp/agent-buddy/commit/4e77db71667289b7a8e9bdfab8d2f10a802b42ee))
* retain window companions and clarify native feedback ([bfa8a18](https://github.com/dcc-mcp/agent-buddy/commit/bfa8a185e401a9e4b6e61ff9badf2f9b49202b24))
* share one desktop companion and perch on the window rim ([f479d37](https://github.com/dcc-mcp/agent-buddy/commit/f479d37c3e86af28a52fef8ddf0834ccdf97ff7e))
* simplify cue-only session retention predicate for clippy ([8bdd591](https://github.com/dcc-mcp/agent-buddy/commit/8bdd5912497a351c792f8a8bff4e75648537045a))
* stabilize discovery test and finalize cue aim space contract ([f4ae291](https://github.com/dcc-mcp/agent-buddy/commit/f4ae2919d569883d3879cfb11da34e285f18e409))
* use aim-window DPI and gate love eyes on pet gestures ([9526350](https://github.com/dcc-mcp/agent-buddy/commit/9526350ac5b3ccacff0489c6d92e816e3a8cdf97))


### Performance Improvements

* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([0faf4df](https://github.com/dcc-mcp/agent-buddy/commit/0faf4df2b6f7a9703ef44327dfd762c67610354f))
* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([7f2eb79](https://github.com/dcc-mcp/agent-buddy/commit/7f2eb79ce372e632ac2ac21e64bd828b22109340))


### Documentation

* **rfc:** add RFC-0003 virtual stage animations aligned with Studio 0.2.0-rc.1 ([#27](https://github.com/dcc-mcp/agent-buddy/issues/27)) ([6f25f30](https://github.com/dcc-mcp/agent-buddy/commit/6f25f3006ef2de21e79326d2cd8ee70322de2a0b))

## [0.3.3](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.2...v0.3.3) (2026-12-13)


### Features

* add connection-owned sync emission ([5da8cd3](https://github.com/dcc-mcp/agent-buddy/commit/5da8cd3de22ab2bedff919db19a17e0b89a23c12))
* anchor tool companions outside native windows ([1c46d8c](https://github.com/dcc-mcp/agent-buddy/commit/1c46d8c0154730cf6d18e86e89a3a1fdc1c8abf1))
* animate contextual rest and single capture sweeps ([498c695](https://github.com/dcc-mcp/agent-buddy/commit/498c6955b362053b0dcd1235ff675169463aed99))
* animate DCC Buddy portraits and typed tool activity ([8fc8144](https://github.com/dcc-mcp/agent-buddy/commit/8fc8144bb30a6923f81536efe5e5edd71e1a75fc))
* animate DCC Buddy portraits and typed tool activity ([5d0bc57](https://github.com/dcc-mcp/agent-buddy/commit/5d0bc57c6cc3babad8214fd87d341bb6582af2bd))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([491b693](https://github.com/dcc-mcp/agent-buddy/commit/491b693dbd755ab52d149a503cd284a4c1241a51))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([44134f7](https://github.com/dcc-mcp/agent-buddy/commit/44134f7cf0ff7a26e754f50863baf63d806dfe87))
* **cli:** document emit enums and expose CUA session binding ([adf7f21](https://github.com/dcc-mcp/agent-buddy/commit/adf7f21bb6b4ded68dc444ca72129feb53bf16b1))
* companion expressions, work-semantic gestures, facing, open skins and demo tooling ([881c014](https://github.com/dcc-mcp/agent-buddy/commit/881c0141f0feefc5e847fec1e43ffc2ee80fa708))
* companion expressions, work-semantic gestures, facing/aim, open skins, demo tooling ([2fda66a](https://github.com/dcc-mcp/agent-buddy/commit/2fda66a984e3108090a3fba397127f963831de02))
* pass dispatched agent identity to DCC workers ([b135b94](https://github.com/dcc-mcp/agent-buddy/commit/b135b94a927531ff6c664070b0362d558c82ebf0))
* scope native actor work to its IPC connection ([4204206](https://github.com/dcc-mcp/agent-buddy/commit/42042063d32da9af69f3f4ffbb28f880b769d429))
* ship studio companions and character motion presets ([221828e](https://github.com/dcc-mcp/agent-buddy/commit/221828e586ba984a2ddfac3217d78b8498967457))
* ship studio companions and character motion presets ([049de46](https://github.com/dcc-mcp/agent-buddy/commit/049de46ff7c30bd4070b2f658629e42d0b8fb1ad))
* show when the daemon needs a restart ([76ebca7](https://github.com/dcc-mcp/agent-buddy/commit/76ebca7d16b56d4639954738ac46ca399af812e1))
* show when the daemon needs a restart ([424d31a](https://github.com/dcc-mcp/agent-buddy/commit/424d31ac184f925be28ab06cf60a3dd4ce74a1c0))
* **update:** add dcc-mcp-update-policy/v1 async self-update and paired skill sync ([#33](https://github.com/dcc-mcp/agent-buddy/issues/33)) ([41578e3](https://github.com/dcc-mcp/agent-buddy/commit/41578e340217238fdf2e67223b0412db1b53f633))


### Bug Fixes

* address re-review cues for aim resolution, beam clipping and cue timing ([c1b649c](https://github.com/dcc-mcp/agent-buddy/commit/c1b649c9efad89e9f972bf9f381c006928cb91ed))
* avoid active input visuals while waiting ([fe2f75a](https://github.com/dcc-mcp/agent-buddy/commit/fe2f75a5ce23ca270312afaec93dd2ef6231955e))
* carry cue aim coordinate space independently of body placement ([c941248](https://github.com/dcc-mcp/agent-buddy/commit/c9412488f12c3f308382cc87b7baf9df739bd15d))
* **cli:** discover live companion endpoint for ensure and status ([63b6459](https://github.com/dcc-mcp/agent-buddy/commit/63b64597f40e31e2e9f4f539c14b136a617e2b34))
* **cli:** discover live companion endpoint for ensure and status ([c3096af](https://github.com/dcc-mcp/agent-buddy/commit/c3096af52911f1b800543442b3ef221419b02ba1))
* **cli:** keep explicit endpoint authoritative for ensure/status ([9449eb8](https://github.com/dcc-mcp/agent-buddy/commit/9449eb83bae315dd94d99f4202c775cccceb970e))
* **cli:** lock endpoints configured via environment variables ([6a2ca18](https://github.com/dcc-mcp/agent-buddy/commit/6a2ca186be578893fb4ddbebe1050070f3d126b7))
* **cli:** scope session binding verification to the queried session ([ef0aec1](https://github.com/dcc-mcp/agent-buddy/commit/ef0aec17e33593b09d83dd1ef4b1bbc88b64ce36))
* **cli:** verify CUA session binding from daemon state and reject out-of-range pid ([e073e47](https://github.com/dcc-mcp/agent-buddy/commit/e073e47240da8eb0e2b1b9007e2f6184b2853058))
* compare restart hint against the executable a restart launches ([c61d904](https://github.com/dcc-mcp/agent-buddy/commit/c61d9041fe7625ea707d23b5e91d93a90cdb7b1d))
* **daemon:** enforce single highest-version companion and automatic eviction ([16dbd10](https://github.com/dcc-mcp/agent-buddy/commit/16dbd103af8d9f5bb57412de3b2e3a060b7039ad))
* **daemon:** enforce single highest-version companion and automatic eviction ([1f66563](https://github.com/dcc-mcp/agent-buddy/commit/1f665637028466b60a3f6c807c62fe98d9d147c3))
* distinguish pending verification from active work ([1579d2e](https://github.com/dcc-mcp/agent-buddy/commit/1579d2e771dbde08263fe612a28c8da2ef5b1313))
* isolate actor ownership and recover presentation state ([890a2d2](https://github.com/dcc-mcp/agent-buddy/commit/890a2d2455c1b220850793daba3b22dc497dab2d))
* **js:** read expected pack version from package.json ([8fdbd2f](https://github.com/dcc-mcp/agent-buddy/commit/8fdbd2f143f3bddbd11264e0a333fb403b77f227))
* keep passive feedback on the attached window rim ([057a9cb](https://github.com/dcc-mcp/agent-buddy/commit/057a9cb72b90e3a8a2d778390f77fd282f76fed2))
* label current companion activity and results ([351a64b](https://github.com/dcc-mcp/agent-buddy/commit/351a64bdc1b4355a6c4d8e94f88f3d89ae873784))
* match CUA target binding when daemon omits app name ([b7496d2](https://github.com/dcc-mcp/agent-buddy/commit/b7496d2000539e132f3855178bb17df4937f9b88))
* match CUA target binding when daemon omits app name ([1b0aecb](https://github.com/dcc-mcp/agent-buddy/commit/1b0aecb88a1957ca728b5e86e962b5b9bd3bc619))
* negotiate actor ownership before emitting ([9f9d81f](https://github.com/dcc-mcp/agent-buddy/commit/9f9d81f486b9a072f6255964060557590ed5a4dc))
* **overlay:** preserve queued clears across capture yield ([361a168](https://github.com/dcc-mcp/agent-buddy/commit/361a168bb1ec45ef67d75412c1692235fb8646e2))
* present painted Buddy regions in compact native windows ([4179c8d](https://github.com/dcc-mcp/agent-buddy/commit/4179c8db6699d8e61046663c60bada3e3eb19da3))
* prioritize active input over idle presentation ([69969c5](https://github.com/dcc-mcp/agent-buddy/commit/69969c50e6089647651a68e83171c42fd91f646e))
* release the Unix desktop lease before closing its handle ([afa6563](https://github.com/dcc-mcp/agent-buddy/commit/afa6563104ca7b8714c0fe96ec14845d1b82d664))
* **renderer:** expire arrival notices and preserve companion lifecycle ([5714245](https://github.com/dcc-mcp/agent-buddy/commit/57142458fe7f9221b3c6b8d223cdff8344c614cd))
* **renderer:** replan on child reveal and preserve terminal ops in compaction ([5460376](https://github.com/dcc-mcp/agent-buddy/commit/546037625e2b624ffebf014badd06c01d8a7e71e))
* **renderer:** resolve main window HWND from bound PID when HWND is absent or stale ([#25](https://github.com/dcc-mcp/agent-buddy/issues/25)) ([de9b1aa](https://github.com/dcc-mcp/agent-buddy/commit/de9b1aa68173bb30e799546e1c6f39f4cde30553))
* resolve confirmed re-review findings for cue aim, cues and render state ([60f90ab](https://github.com/dcc-mcp/agent-buddy/commit/60f90ab97b05bc58205e5df84005b843ae247930))
* retain leased specialists at stable window rim stations ([4e77db7](https://github.com/dcc-mcp/agent-buddy/commit/4e77db71667289b7a8e9bdfab8d2f10a802b42ee))
* retain window companions and clarify native feedback ([bfa8a18](https://github.com/dcc-mcp/agent-buddy/commit/bfa8a185e401a9e4b6e61ff9badf2f9b49202b24))
* share one desktop companion and perch on the window rim ([f479d37](https://github.com/dcc-mcp/agent-buddy/commit/f479d37c3e86af28a52fef8ddf0834ccdf97ff7e))
* simplify cue-only session retention predicate for clippy ([8bdd591](https://github.com/dcc-mcp/agent-buddy/commit/8bdd5912497a351c792f8a8bff4e75648537045a))
* stabilize discovery test and finalize cue aim space contract ([f4ae291](https://github.com/dcc-mcp/agent-buddy/commit/f4ae2919d569883d3879cfb11da34e285f18e409))
* use aim-window DPI and gate love eyes on pet gestures ([9526350](https://github.com/dcc-mcp/agent-buddy/commit/9526350ac5b3ccacff0489c6d92e816e3a8cdf97))


### Performance Improvements

* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([0faf4df](https://github.com/dcc-mcp/agent-buddy/commit/0faf4df2b6f7a9703ef44327dfd762c67610354f))
* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([7f2eb79](https://github.com/dcc-mcp/agent-buddy/commit/7f2eb79ce372e632ac2ac21e64bd828b22109340))


### Documentation

* **rfc:** add RFC-0003 virtual stage animations aligned with Studio 0.2.0-rc.1 ([#27](https://github.com/dcc-mcp/agent-buddy/issues/27)) ([6f25f30](https://github.com/dcc-mcp/agent-buddy/commit/6f25f3006ef2de21e79326d2cd8ee70322de2a0b))

## [0.3.2](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.1...v0.3.2) (2026-12-13)


### Features

* add connection-owned sync emission ([5da8cd3](https://github.com/dcc-mcp/agent-buddy/commit/5da8cd3de22ab2bedff919db19a17e0b89a23c12))
* anchor tool companions outside native windows ([1c46d8c](https://github.com/dcc-mcp/agent-buddy/commit/1c46d8c0154730cf6d18e86e89a3a1fdc1c8abf1))
* animate contextual rest and single capture sweeps ([498c695](https://github.com/dcc-mcp/agent-buddy/commit/498c6955b362053b0dcd1235ff675169463aed99))
* animate DCC Buddy portraits and typed tool activity ([8fc8144](https://github.com/dcc-mcp/agent-buddy/commit/8fc8144bb30a6923f81536efe5e5edd71e1a75fc))
* animate DCC Buddy portraits and typed tool activity ([5d0bc57](https://github.com/dcc-mcp/agent-buddy/commit/5d0bc57c6cc3babad8214fd87d341bb6582af2bd))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([491b693](https://github.com/dcc-mcp/agent-buddy/commit/491b693dbd755ab52d149a503cd284a4c1241a51))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([44134f7](https://github.com/dcc-mcp/agent-buddy/commit/44134f7cf0ff7a26e754f50863baf63d806dfe87))
* **cli:** document emit enums and expose CUA session binding ([adf7f21](https://github.com/dcc-mcp/agent-buddy/commit/adf7f21bb6b4ded68dc444ca72129feb53bf16b1))
* companion expressions, work-semantic gestures, facing, open skins and demo tooling ([881c014](https://github.com/dcc-mcp/agent-buddy/commit/881c0141f0feefc5e847fec1e43ffc2ee80fa708))
* companion expressions, work-semantic gestures, facing/aim, open skins, demo tooling ([2fda66a](https://github.com/dcc-mcp/agent-buddy/commit/2fda66a984e3108090a3fba397127f963831de02))
* pass dispatched agent identity to DCC workers ([b135b94](https://github.com/dcc-mcp/agent-buddy/commit/b135b94a927531ff6c664070b0362d558c82ebf0))
* scope native actor work to its IPC connection ([4204206](https://github.com/dcc-mcp/agent-buddy/commit/42042063d32da9af69f3f4ffbb28f880b769d429))
* ship studio companions and character motion presets ([221828e](https://github.com/dcc-mcp/agent-buddy/commit/221828e586ba984a2ddfac3217d78b8498967457))
* ship studio companions and character motion presets ([049de46](https://github.com/dcc-mcp/agent-buddy/commit/049de46ff7c30bd4070b2f658629e42d0b8fb1ad))
* show when the daemon needs a restart ([76ebca7](https://github.com/dcc-mcp/agent-buddy/commit/76ebca7d16b56d4639954738ac46ca399af812e1))
* show when the daemon needs a restart ([424d31a](https://github.com/dcc-mcp/agent-buddy/commit/424d31ac184f925be28ab06cf60a3dd4ce74a1c0))
* **update:** add dcc-mcp-update-policy/v1 async self-update and paired skill sync ([#33](https://github.com/dcc-mcp/agent-buddy/issues/33)) ([41578e3](https://github.com/dcc-mcp/agent-buddy/commit/41578e340217238fdf2e67223b0412db1b53f633))


### Bug Fixes

* address re-review cues for aim resolution, beam clipping and cue timing ([c1b649c](https://github.com/dcc-mcp/agent-buddy/commit/c1b649c9efad89e9f972bf9f381c006928cb91ed))
* avoid active input visuals while waiting ([fe2f75a](https://github.com/dcc-mcp/agent-buddy/commit/fe2f75a5ce23ca270312afaec93dd2ef6231955e))
* carry cue aim coordinate space independently of body placement ([c941248](https://github.com/dcc-mcp/agent-buddy/commit/c9412488f12c3f308382cc87b7baf9df739bd15d))
* **cli:** discover live companion endpoint for ensure and status ([63b6459](https://github.com/dcc-mcp/agent-buddy/commit/63b64597f40e31e2e9f4f539c14b136a617e2b34))
* **cli:** discover live companion endpoint for ensure and status ([c3096af](https://github.com/dcc-mcp/agent-buddy/commit/c3096af52911f1b800543442b3ef221419b02ba1))
* **cli:** keep explicit endpoint authoritative for ensure/status ([9449eb8](https://github.com/dcc-mcp/agent-buddy/commit/9449eb83bae315dd94d99f4202c775cccceb970e))
* **cli:** lock endpoints configured via environment variables ([6a2ca18](https://github.com/dcc-mcp/agent-buddy/commit/6a2ca186be578893fb4ddbebe1050070f3d126b7))
* **cli:** scope session binding verification to the queried session ([ef0aec1](https://github.com/dcc-mcp/agent-buddy/commit/ef0aec17e33593b09d83dd1ef4b1bbc88b64ce36))
* **cli:** verify CUA session binding from daemon state and reject out-of-range pid ([e073e47](https://github.com/dcc-mcp/agent-buddy/commit/e073e47240da8eb0e2b1b9007e2f6184b2853058))
* compare restart hint against the executable a restart launches ([c61d904](https://github.com/dcc-mcp/agent-buddy/commit/c61d9041fe7625ea707d23b5e91d93a90cdb7b1d))
* **daemon:** enforce single highest-version companion and automatic eviction ([16dbd10](https://github.com/dcc-mcp/agent-buddy/commit/16dbd103af8d9f5bb57412de3b2e3a060b7039ad))
* **daemon:** enforce single highest-version companion and automatic eviction ([1f66563](https://github.com/dcc-mcp/agent-buddy/commit/1f665637028466b60a3f6c807c62fe98d9d147c3))
* distinguish pending verification from active work ([1579d2e](https://github.com/dcc-mcp/agent-buddy/commit/1579d2e771dbde08263fe612a28c8da2ef5b1313))
* isolate actor ownership and recover presentation state ([890a2d2](https://github.com/dcc-mcp/agent-buddy/commit/890a2d2455c1b220850793daba3b22dc497dab2d))
* **js:** read expected pack version from package.json ([8fdbd2f](https://github.com/dcc-mcp/agent-buddy/commit/8fdbd2f143f3bddbd11264e0a333fb403b77f227))
* keep passive feedback on the attached window rim ([057a9cb](https://github.com/dcc-mcp/agent-buddy/commit/057a9cb72b90e3a8a2d778390f77fd282f76fed2))
* label current companion activity and results ([351a64b](https://github.com/dcc-mcp/agent-buddy/commit/351a64bdc1b4355a6c4d8e94f88f3d89ae873784))
* match CUA target binding when daemon omits app name ([b7496d2](https://github.com/dcc-mcp/agent-buddy/commit/b7496d2000539e132f3855178bb17df4937f9b88))
* match CUA target binding when daemon omits app name ([1b0aecb](https://github.com/dcc-mcp/agent-buddy/commit/1b0aecb88a1957ca728b5e86e962b5b9bd3bc619))
* negotiate actor ownership before emitting ([9f9d81f](https://github.com/dcc-mcp/agent-buddy/commit/9f9d81f486b9a072f6255964060557590ed5a4dc))
* **overlay:** preserve queued clears across capture yield ([361a168](https://github.com/dcc-mcp/agent-buddy/commit/361a168bb1ec45ef67d75412c1692235fb8646e2))
* present painted Buddy regions in compact native windows ([4179c8d](https://github.com/dcc-mcp/agent-buddy/commit/4179c8db6699d8e61046663c60bada3e3eb19da3))
* prioritize active input over idle presentation ([69969c5](https://github.com/dcc-mcp/agent-buddy/commit/69969c50e6089647651a68e83171c42fd91f646e))
* release the Unix desktop lease before closing its handle ([afa6563](https://github.com/dcc-mcp/agent-buddy/commit/afa6563104ca7b8714c0fe96ec14845d1b82d664))
* **renderer:** expire arrival notices and preserve companion lifecycle ([5714245](https://github.com/dcc-mcp/agent-buddy/commit/57142458fe7f9221b3c6b8d223cdff8344c614cd))
* **renderer:** replan on child reveal and preserve terminal ops in compaction ([5460376](https://github.com/dcc-mcp/agent-buddy/commit/546037625e2b624ffebf014badd06c01d8a7e71e))
* **renderer:** resolve main window HWND from bound PID when HWND is absent or stale ([#25](https://github.com/dcc-mcp/agent-buddy/issues/25)) ([de9b1aa](https://github.com/dcc-mcp/agent-buddy/commit/de9b1aa68173bb30e799546e1c6f39f4cde30553))
* resolve confirmed re-review findings for cue aim, cues and render state ([60f90ab](https://github.com/dcc-mcp/agent-buddy/commit/60f90ab97b05bc58205e5df84005b843ae247930))
* retain leased specialists at stable window rim stations ([4e77db7](https://github.com/dcc-mcp/agent-buddy/commit/4e77db71667289b7a8e9bdfab8d2f10a802b42ee))
* retain window companions and clarify native feedback ([bfa8a18](https://github.com/dcc-mcp/agent-buddy/commit/bfa8a185e401a9e4b6e61ff9badf2f9b49202b24))
* share one desktop companion and perch on the window rim ([f479d37](https://github.com/dcc-mcp/agent-buddy/commit/f479d37c3e86af28a52fef8ddf0834ccdf97ff7e))
* simplify cue-only session retention predicate for clippy ([8bdd591](https://github.com/dcc-mcp/agent-buddy/commit/8bdd5912497a351c792f8a8bff4e75648537045a))
* stabilize discovery test and finalize cue aim space contract ([f4ae291](https://github.com/dcc-mcp/agent-buddy/commit/f4ae2919d569883d3879cfb11da34e285f18e409))
* use aim-window DPI and gate love eyes on pet gestures ([9526350](https://github.com/dcc-mcp/agent-buddy/commit/9526350ac5b3ccacff0489c6d92e816e3a8cdf97))


### Performance Improvements

* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([0faf4df](https://github.com/dcc-mcp/agent-buddy/commit/0faf4df2b6f7a9703ef44327dfd762c67610354f))
* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([7f2eb79](https://github.com/dcc-mcp/agent-buddy/commit/7f2eb79ce372e632ac2ac21e64bd828b22109340))


### Documentation

* **rfc:** add RFC-0003 virtual stage animations aligned with Studio 0.2.0-rc.1 ([#27](https://github.com/dcc-mcp/agent-buddy/issues/27)) ([6f25f30](https://github.com/dcc-mcp/agent-buddy/commit/6f25f3006ef2de21e79326d2cd8ee70322de2a0b))

## [0.3.1](https://github.com/dcc-mcp/agent-buddy/compare/v0.3.0...v0.3.1) (2026-12-13)


### Features

* add connection-owned sync emission ([5da8cd3](https://github.com/dcc-mcp/agent-buddy/commit/5da8cd3de22ab2bedff919db19a17e0b89a23c12))
* anchor tool companions outside native windows ([1c46d8c](https://github.com/dcc-mcp/agent-buddy/commit/1c46d8c0154730cf6d18e86e89a3a1fdc1c8abf1))
* animate contextual rest and single capture sweeps ([498c695](https://github.com/dcc-mcp/agent-buddy/commit/498c6955b362053b0dcd1235ff675169463aed99))
* animate DCC Buddy portraits and typed tool activity ([8fc8144](https://github.com/dcc-mcp/agent-buddy/commit/8fc8144bb30a6923f81536efe5e5edd71e1a75fc))
* animate DCC Buddy portraits and typed tool activity ([5d0bc57](https://github.com/dcc-mcp/agent-buddy/commit/5d0bc57c6cc3babad8214fd87d341bb6582af2bd))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([491b693](https://github.com/dcc-mcp/agent-buddy/commit/491b693dbd755ab52d149a503cd284a4c1241a51))
* animate DCC Buddy with the illustrated cast and Xiao C variants ([44134f7](https://github.com/dcc-mcp/agent-buddy/commit/44134f7cf0ff7a26e754f50863baf63d806dfe87))
* **cli:** document emit enums and expose CUA session binding ([adf7f21](https://github.com/dcc-mcp/agent-buddy/commit/adf7f21bb6b4ded68dc444ca72129feb53bf16b1))
* companion expressions, work-semantic gestures, facing, open skins and demo tooling ([881c014](https://github.com/dcc-mcp/agent-buddy/commit/881c0141f0feefc5e847fec1e43ffc2ee80fa708))
* companion expressions, work-semantic gestures, facing/aim, open skins, demo tooling ([2fda66a](https://github.com/dcc-mcp/agent-buddy/commit/2fda66a984e3108090a3fba397127f963831de02))
* pass dispatched agent identity to DCC workers ([b135b94](https://github.com/dcc-mcp/agent-buddy/commit/b135b94a927531ff6c664070b0362d558c82ebf0))
* scope native actor work to its IPC connection ([4204206](https://github.com/dcc-mcp/agent-buddy/commit/42042063d32da9af69f3f4ffbb28f880b769d429))
* ship studio companions and character motion presets ([221828e](https://github.com/dcc-mcp/agent-buddy/commit/221828e586ba984a2ddfac3217d78b8498967457))
* ship studio companions and character motion presets ([049de46](https://github.com/dcc-mcp/agent-buddy/commit/049de46ff7c30bd4070b2f658629e42d0b8fb1ad))
* show when the daemon needs a restart ([76ebca7](https://github.com/dcc-mcp/agent-buddy/commit/76ebca7d16b56d4639954738ac46ca399af812e1))
* show when the daemon needs a restart ([424d31a](https://github.com/dcc-mcp/agent-buddy/commit/424d31ac184f925be28ab06cf60a3dd4ce74a1c0))
* **update:** add dcc-mcp-update-policy/v1 async self-update and paired skill sync ([#33](https://github.com/dcc-mcp/agent-buddy/issues/33)) ([41578e3](https://github.com/dcc-mcp/agent-buddy/commit/41578e340217238fdf2e67223b0412db1b53f633))


### Bug Fixes

* address re-review cues for aim resolution, beam clipping and cue timing ([c1b649c](https://github.com/dcc-mcp/agent-buddy/commit/c1b649c9efad89e9f972bf9f381c006928cb91ed))
* avoid active input visuals while waiting ([fe2f75a](https://github.com/dcc-mcp/agent-buddy/commit/fe2f75a5ce23ca270312afaec93dd2ef6231955e))
* carry cue aim coordinate space independently of body placement ([c941248](https://github.com/dcc-mcp/agent-buddy/commit/c9412488f12c3f308382cc87b7baf9df739bd15d))
* **cli:** discover live companion endpoint for ensure and status ([63b6459](https://github.com/dcc-mcp/agent-buddy/commit/63b64597f40e31e2e9f4f539c14b136a617e2b34))
* **cli:** discover live companion endpoint for ensure and status ([c3096af](https://github.com/dcc-mcp/agent-buddy/commit/c3096af52911f1b800543442b3ef221419b02ba1))
* **cli:** keep explicit endpoint authoritative for ensure/status ([9449eb8](https://github.com/dcc-mcp/agent-buddy/commit/9449eb83bae315dd94d99f4202c775cccceb970e))
* **cli:** lock endpoints configured via environment variables ([6a2ca18](https://github.com/dcc-mcp/agent-buddy/commit/6a2ca186be578893fb4ddbebe1050070f3d126b7))
* **cli:** scope session binding verification to the queried session ([ef0aec1](https://github.com/dcc-mcp/agent-buddy/commit/ef0aec17e33593b09d83dd1ef4b1bbc88b64ce36))
* **cli:** verify CUA session binding from daemon state and reject out-of-range pid ([e073e47](https://github.com/dcc-mcp/agent-buddy/commit/e073e47240da8eb0e2b1b9007e2f6184b2853058))
* compare restart hint against the executable a restart launches ([c61d904](https://github.com/dcc-mcp/agent-buddy/commit/c61d9041fe7625ea707d23b5e91d93a90cdb7b1d))
* **daemon:** enforce single highest-version companion and automatic eviction ([16dbd10](https://github.com/dcc-mcp/agent-buddy/commit/16dbd103af8d9f5bb57412de3b2e3a060b7039ad))
* **daemon:** enforce single highest-version companion and automatic eviction ([1f66563](https://github.com/dcc-mcp/agent-buddy/commit/1f665637028466b60a3f6c807c62fe98d9d147c3))
* distinguish pending verification from active work ([1579d2e](https://github.com/dcc-mcp/agent-buddy/commit/1579d2e771dbde08263fe612a28c8da2ef5b1313))
* isolate actor ownership and recover presentation state ([890a2d2](https://github.com/dcc-mcp/agent-buddy/commit/890a2d2455c1b220850793daba3b22dc497dab2d))
* **js:** read expected pack version from package.json ([8fdbd2f](https://github.com/dcc-mcp/agent-buddy/commit/8fdbd2f143f3bddbd11264e0a333fb403b77f227))
* keep passive feedback on the attached window rim ([057a9cb](https://github.com/dcc-mcp/agent-buddy/commit/057a9cb72b90e3a8a2d778390f77fd282f76fed2))
* label current companion activity and results ([351a64b](https://github.com/dcc-mcp/agent-buddy/commit/351a64bdc1b4355a6c4d8e94f88f3d89ae873784))
* match CUA target binding when daemon omits app name ([b7496d2](https://github.com/dcc-mcp/agent-buddy/commit/b7496d2000539e132f3855178bb17df4937f9b88))
* match CUA target binding when daemon omits app name ([1b0aecb](https://github.com/dcc-mcp/agent-buddy/commit/1b0aecb88a1957ca728b5e86e962b5b9bd3bc619))
* negotiate actor ownership before emitting ([9f9d81f](https://github.com/dcc-mcp/agent-buddy/commit/9f9d81f486b9a072f6255964060557590ed5a4dc))
* **overlay:** preserve queued clears across capture yield ([361a168](https://github.com/dcc-mcp/agent-buddy/commit/361a168bb1ec45ef67d75412c1692235fb8646e2))
* present painted Buddy regions in compact native windows ([4179c8d](https://github.com/dcc-mcp/agent-buddy/commit/4179c8db6699d8e61046663c60bada3e3eb19da3))
* prioritize active input over idle presentation ([69969c5](https://github.com/dcc-mcp/agent-buddy/commit/69969c50e6089647651a68e83171c42fd91f646e))
* release the Unix desktop lease before closing its handle ([afa6563](https://github.com/dcc-mcp/agent-buddy/commit/afa6563104ca7b8714c0fe96ec14845d1b82d664))
* **renderer:** expire arrival notices and preserve companion lifecycle ([5714245](https://github.com/dcc-mcp/agent-buddy/commit/57142458fe7f9221b3c6b8d223cdff8344c614cd))
* **renderer:** replan on child reveal and preserve terminal ops in compaction ([5460376](https://github.com/dcc-mcp/agent-buddy/commit/546037625e2b624ffebf014badd06c01d8a7e71e))
* **renderer:** resolve main window HWND from bound PID when HWND is absent or stale ([#25](https://github.com/dcc-mcp/agent-buddy/issues/25)) ([de9b1aa](https://github.com/dcc-mcp/agent-buddy/commit/de9b1aa68173bb30e799546e1c6f39f4cde30553))
* resolve confirmed re-review findings for cue aim, cues and render state ([60f90ab](https://github.com/dcc-mcp/agent-buddy/commit/60f90ab97b05bc58205e5df84005b843ae247930))
* retain leased specialists at stable window rim stations ([4e77db7](https://github.com/dcc-mcp/agent-buddy/commit/4e77db71667289b7a8e9bdfab8d2f10a802b42ee))
* retain window companions and clarify native feedback ([bfa8a18](https://github.com/dcc-mcp/agent-buddy/commit/bfa8a185e401a9e4b6e61ff9badf2f9b49202b24))
* share one desktop companion and perch on the window rim ([f479d37](https://github.com/dcc-mcp/agent-buddy/commit/f479d37c3e86af28a52fef8ddf0834ccdf97ff7e))
* simplify cue-only session retention predicate for clippy ([8bdd591](https://github.com/dcc-mcp/agent-buddy/commit/8bdd5912497a351c792f8a8bff4e75648537045a))
* stabilize discovery test and finalize cue aim space contract ([f4ae291](https://github.com/dcc-mcp/agent-buddy/commit/f4ae2919d569883d3879cfb11da34e285f18e409))
* use aim-window DPI and gate love eyes on pet gestures ([9526350](https://github.com/dcc-mcp/agent-buddy/commit/9526350ac5b3ccacff0489c6d92e816e3a8cdf97))


### Performance Improvements

* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([0faf4df](https://github.com/dcc-mcp/agent-buddy/commit/0faf4df2b6f7a9703ef44327dfd762c67610354f))
* **renderer:** adaptive FPS pacing, hot-path rendering speedup, and smart Dynamic Island placement ([7f2eb79](https://github.com/dcc-mcp/agent-buddy/commit/7f2eb79ce372e632ac2ac21e64bd828b22109340))


### Documentation

* **rfc:** add RFC-0003 virtual stage animations aligned with Studio 0.2.0-rc.1 ([#27](https://github.com/dcc-mcp/agent-buddy/issues/27)) ([6f25f30](https://github.com/dcc-mcp/agent-buddy/commit/6f25f3006ef2de21e79326d2cd8ee70322de2a0b))

## 0.3.0 — DCC Buddy

- **Install names:** the CLI is `agent-buddy`; the companion service is `agent-buddy-daemon`. Rust crates use the `agent-buddy-` prefix, Python imports `agent_buddy`, Node imports `agent-buddy`, and C++ includes `<agent_buddy/client.hpp>`.
- **One host-independent contract:** producers send protocol v2 over a local Windows named pipe or Unix socket. A session ID and a status are enough for an ordinary CLI or worker; a DCC name, native window handle and renderer are optional. The HTTP/SSE/WebSocket interface is an observer, not a command channel.
- **Startup is explicit:** use `agent-buddy daemon` in the foreground, `agent-buddy ensure` for managed startup, or `--headless` on the daemon for API-only use. Merely connecting an SDK should not launch a GUI. Rust and Python hosts that intentionally relied on automatic startup can set `AGENT_BUDDY_AUTO_ENSURE=1`.
- **Daemon lifecycle:** sidecarkit 0.3.0 manages native daemon instances and guardian restarts. It does not change the v2 event format or introduce a dependency for Python, JavaScript or C++ consumers.
- **Compatibility:** prefer `AGENT_BUDDY_*` over legacy `DCC_BUDDY_*` settings. Preserve the existing agent-buddy native endpoints, discovery and v2 JSON wire spellings; do not rewrite them in deployed clients. Do not run old and new daemons on the same endpoint. Old examples using TCP writers, HTTP POST or v1 `action` / `progress` records are not compatible with the v2 daemon; send a `status` with optional `detail` and `progress` instead.
- **Distribution:** versioned platform archives and their install manifests, native binaries, the Python wheel and npm tarball are released together on [GitHub](https://github.com/dcc-mcp/agent-buddy/releases). C++ headers are available in the matching source tag. No change to the repository URL or to an external DCC package catalog is required.

See the [README](README.md) for install commands and the [daemon guide](docs/USING-DAEMON.md) for endpoint configuration.
