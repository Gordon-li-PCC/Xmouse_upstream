# Localization change log

## 2026-12-12 — XMouse 1.2.1 Chinese interface

Base: `85b0d697743f43a8451951f3205af855069d76c4`

- Added 791 Simplified Chinese display entries and rendering-time translation.
- Added **中文 / English** switching at the top of the More / 设置 page.
- Persisted the selection in `langEn`, with Chinese as the default for new and
  older settings files. Existing profile and protocol formats are preserved.
- Translated shared widgets, directly painted text, overlays, app-supplied dialog
  titles, built-in descriptions, status messages and known errors.
- Added Chinese action search alongside the original English search.
- Bundled Noto Sans SC Regular as a fallback with its upstream OFL license.
- Added regression tests for settings compatibility, language persistence,
  bilingual labels, dynamic messages and pointer clicks on both language options.
- Corrected texture-delta disposal in three headless test-frame helpers. The
  untouched original baseline reproduced the same six test failures before this
  test-only correction (144 passed, 6 failed, 3 ignored).
- Updated the fake-plugin test helper to read Cargo's JSON artifact path instead
  of assuming the old `target/<profile>/deps` directory layout.
- Restricted console-count templates to numeric counts and valid plural suffixes
  so they cannot consume ordinary status messages. Added a cross-template
  regression test.

## Verification

- `cargo test --locked`: 158 library tests, 1 simulated-console test and 8 plugin
  integration tests passed; 3 original library tests remain ignored. No failures.
- `cargo build --locked --release --bin xmouse`: passed on Windows x64 / MSVC.
- All 627 distinct Chinese characters used by the catalog have bundled glyphs.
- Checked the running release binary in both languages, clicked both language
  options and verified that the selection survives restart in both directions.
- Checked the selector at the original 900×600 minimum client size.
- Visually inspected the home, settings, keyboard, sensitivity, profiles, console
  picker, controller test, picture, press-once and Xbox setup pages.
- All GUI runs used isolated demonstration settings. These checks do not claim
  real-console streaming verification for this localization build.

## 2026-12-12 — Reuse the XStreamPad 1.1.0 home status card

- Adapted the top-left home card from XStreamPad 1.1.0: account name and state,
  selected console, power and connection state, the gear settings button and
  controller-profile menu. Kept the 1.1.0 position, dimensions, colours and spacing.
- Added src/home_status.rs to contain the card separately from the original home
  controls. Profile choices use XMouse's existing select-and-save implementation.
- Adapted the 1.1.0 asynchronous Xbox profile lookup to the existing authentication
  client. Lookup failure displays Unavailable without changing sign-in state.
- Demo mode uses a fixed DemoPlayer name and does not request a real account.
- Plugin platforms show their own account configuration and pairing state instead
  of borrowing the Xbox identity or claiming that a PSN session is signed in.
- Added 18 translations (809 total); long names stay inside the card, with their
  full values available on hover. Account and console names are displayed literally.
- Added seven regression tests covering response parsing, unavailable names,
  plugin account state, power values, bilingual button clicks and 900×600 layout
  with long names. Full regression: 165 library + 1 simulated-console + 8 plugin
  tests passed, zero failures; 3 original library tests remain ignored.
- Verified that all 627 distinct Chinese catalog characters have bundled glyphs.

### Home card verification

- Full regression after the complete-card interaction test: 165 library tests,
  1 simulated-console test and 8 plugin tests passed (174 total), zero failures;
  3 original library tests remain ignored.
- The complete-card egui test clicked the gear and selected a different profile
  through its popup, verifying the actions dispatched to the existing app paths.
- Visually checked both languages at 1280×820 and the 900×600 minimum client size.
  Screenshots: home-status-zh.png and home-status-en.png.
- Automated native-window clicks could not be confirmed in this desktop session;
  the before-build control also failed to respond. Native-window pointer actions
  remain for manual verification; screenshots are not counted as click validation.
- Used isolated demonstration configuration. Real-account gamertag requests and
  real-console streaming have not been validated for this build.

- Final optimized Windows x64 build passed with cargo build --locked --release --bin xmouse.

## 2026-12-12 — Controller combinations from XStreamPad 1.1.0

- Added Combinations in the drawn-keyboard panel and the List view Controller menu.
  One keyboard key or mouse button can drive multiple controller buttons together.
- Added an optional extraActions profile field. Legacy bindings retain their JSON
  shape, and normalization removes duplicate/invalid extras and preserves None masks.
- Hold, Tap, Toggle and Turbo share their activation across the whole combination.
  Wheel pulses and overlapping taps keep a combination on one interval; toggles
  include extras in their identity. Extra aim buttons use the existing ADS logic.
- Added a draft picker with at least two buttons required to Apply. Cancel leaves
  the saved binding untouched. Extras can be edited or cleared, and choosing a
  single action removes an old combination. Clear is at the top of its popup.
- Keyboard chips, list subtitles, the press-once list, session legend and game
  hints recognize the complete combination. Xbox / PlayStation names remain
  display-only and do not change serialized action values.
- Added seven translations (816 total). All 628 distinct Chinese characters
  have bundled glyphs. No dependency, upstream version or license changes.
- Added 3 egui interaction tests and 16 profile/mapping regression tests.
  The focused set passes, including save/cancel, single-action restoration,
  legacy storage, synchronous releases, fast taps, repeats, layer fallback and
  masks, wheel gaps, toggle identity, ADS and reset.
- Final regression and native-window display verification are recorded below
  once completed. No real-console verification is claimed for this local build.

### Final combination verification

- Full regression: 169 library + 16 combination integration + 1 simulated-console
  + 8 plugin tests passed (194 total), zero failures, 3 original tests ignored.
- The 4 new egui tests exercise both editor views, save, cancel, single-action
  restoration, clearing extras and bilingual 900x600 modal layout with all 17
  buttons selected. The 16 mapping/storage tests cover the behavior listed above.
- Optimized Windows x64 / MSVC build passed. The final added test is cfg(test)
  only; the tested production implementation matches the release executable.
- Visually inspected the running release Keys page in Chinese and English at
  1280x820 and 900x600. Native clicks remain inconclusive in this desktop session;
  combination interactions and modal bounds are verified by egui input tests.
- Used isolated demonstration settings. Real-console combination delivery has
  not been validated. The original project license and application version remain.

## 2026-12-12 — Synchronize upstream copyright and attribution notice

- Synchronized the full upstream LICENSE notice from commit
  4faa9519609c7230d22b97f283e88f10a51e3ac0 (2026-12-10).
- Retained the original project, author, repository, accessible-attribution
  requirement and commercial-use written-permission notice.
- Added the upstream Copyright & Attribution section to README.
- The CC BY-NC-SA 4.0 legal text is unchanged. Only LICENSE, README and this
  documentation log change in this Git commit; runtime code, dependencies,
  versions, executables and existing archived packages are unchanged.

