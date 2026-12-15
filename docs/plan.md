# ableton-scanner — Explorer metadata for Ableton `.als` files

## Goal

Show Ableton Live Set metadata — the set BPM and the track names — in Windows
Explorer's Details tab, Details pane, Details-view columns, tooltip, and Windows
Search index for `.als` files, through a read-only COM **property handler** for
the `.als` extension.

## Decisions

| Decision | Choice |
|---|---|
| Implementation | Rust + MSVC (`windows` crate for COM, `flate2` for gzip), one x64 DLL |
| Properties | `System.Music.BeatsPerMinute` (BPM, VT_LPWSTR) and custom `Ableton.TrackNames` (VT_VECTOR \| VT_LPWSTR) — nothing else in v1 |
| Install | Elevated PowerShell script: DLL → `%ProgramFiles%\ableton-scanner`, COM + property-handler CLSID keys, `.propdesc` schema registration, `PreviewDetails`/`InfoTip` property lists on `SystemFileAssociations\.als`, `SHChangeNotify`; separate uninstall script |

## Non-goals (v1)

- No write-back: `IsPropertyWritable` → `S_FALSE`, `SetValue` → `STG_E_ACCESSDENIED`,
  `Commit` → no-op.
- No numeric BPM property, no `System.Keywords`/`System.Comment` mirror, no extra
  fields (time signature, plugins, locators, Live version).
- No MSIX packaging (revisit if it is ever worth sharing).
- No `.asd`, `.alp`, `.agr` support.

## Format notes (source of truth for the parser)

- `.als` is gzip (RFC 1952, magic `1F 8B`) wrapping UTF-8 XML. Root element
  `<Ableton MajorVersion= MinorVersion=>`, containing `<LiveSet>`.
- **BPM**: main-track mixer tempo manual —
  Live 12: `LiveSet/MainTrack/DeviceChain/Mixer/Tempo/Manual@Value`;
  Live 11: `.../MasterTrack/...`; older sets use the same `Tempo/Manual` shape.
  Tolerant rule: tempo element inside the main track's device chain, else the
  first `<Manual>` child of a `<Tempo>` element in document order.
- **Track names**: `LiveSet/Tracks/{AudioTrack,MidiTrack,GroupTrack,ReturnTrack}`,
  each `Name/EffectiveName@Value` (fallback `Name/UserName@Value` if non-empty),
  in document order. `MasterTrack`/`MainTrack`, `ReturnTrack` are not listed as
  user tracks except `ReturnTrack` (returns live in `Tracks` in Live 11/12 —
  keep them; they carry names too).
- Guard against decompression bombs: cap inflated bytes (64 MiB) and bail out on
  invalid gzip/XML by returning no properties (never raise).

## Architecture

- `crates/als-core` (lib): streaming parser
  `parse_als(reader: impl Read) -> Result<AlsMeta, ParseError>` where
  `AlsMeta { bpm: Option<f64>, track_names: Vec<String> }`. Inflate and scan; no
  DOM. Unit tests over real fixtures from Live 9–12.
- `crates/als-handler` (cdylib, x64):
  - `DllGetClassObject`, `DllCanUnloadNow`, `DllRegisterServer`/`DllUnregisterServer` optional.
  - `IInitializeWithStream` only (system-supplied stream; works in restricted/indexer process).
    QueryInterface exposes exactly that, so the shell hands us a stream.
  - `IPropertyStore`: fixed key list of the two properties; `GetCount` 2, `GetAt`
    returns keys, `GetValue` inflates+parses lazily once per instance and memoizes.
  - `IPropertyStoreCapabilities::IsPropertyWritable` → `S_FALSE`.
  - Cache: `%LOCALAPPDATA%\ableton-scanner\cache\` keyed by path hash + size + mtime,
    best-effort; disabled when running as the search indexer (LocalSystem).
  - ThreadingModel = Apartment; handler object is per-file, cache access serialized.
- `install/install.ps1`, `install/uninstall.ps1`, `handlers/ableton.propdesc`,
  `handlers/registration.reg` (template).

## Phases

### Phase 0 — toolchain + spike (half a day)
- Install VS Build Tools (MSVC v143, Windows SDK) and rustup (winget).
- Minimal handler returning only `System.Music.BeatsPerMinute` = `"128"` for `.als`,
  registered manually.
- Record observed behaviour for each surface on this Windows build: Details tab,
  Details pane (with `PreviewDetails` list), column picker, tooltip, Search.
- **Decision gate**: if the Win11 Details pane ignores custom/`PreviewDetails`
  fields, revisit the mirror decision (add `System.Keywords`/`System.Comment`
  emission) before Phase 2.

### Phase 1 — parser (`als-core`)
- Parser as specified above; fixtures: a set saved by each of Live 9, 10, 11, 12
  (plus a corrupt file and a non-gzip file).
- Assertions: `cargo test -p als-core`, `cargo clippy --all-targets -- -D warnings`,
  `cargo fmt --check`.

### Phase 2 — handler DLL (`als-handler`)
- COM object, property store, capabilities, cache; `cargo build --release`.

### Phase 3 — properties, schema, installer
- `ableton.propdesc` for `Ableton.TrackNames` (multi-value string, displayable,
  `canShowInShell`, indexable); `PSRegisterPropertySchema` on install, unregister on uninstall.
- Registration: CLSID key with `InProcServer32` (`ThreadingModel=Apartment`),
  `HKLM\...\PropertySystem\PropertyHandlers\.als` → CLSID.
- Property lists on `HKCR\SystemFileAssociations\.als`:
  - `PreviewDetails = prop:System.ItemNameDisplay;System.Size;System.DateModified;System.Music.BeatsPerMinute;Ableton.TrackNames`
  - `InfoTip = prop:System.Music.BeatsPerMinute;Ableton.TrackNames`
- `SHChangeNotify(SHCNE_ASSOCCHANGED)` at the end of install.

### Phase 4 — end-to-end verification
- `tools/Get-ALSProperties.ps1`: calls `SHGetPropertyStoreFromParsingName` on a test
  `.als` and prints both property values; exit 0 only if both match the fixture.
- Registry assertion script; uninstall leaves no keys/schema behind.
- Latency check: parse time per file on a folder of real sets.

## Risks

- **Details pane on Win11** (rewritten pane): custom fields may not render. Mitigated
  by the Phase 0 gate; guaranteed surfaces are Details tab + columns + tooltip.
- **Performance**: Explorer calls the handler on its STA thread for every file in a
  Details view; memoized cache plus size cap keeps it bounded.
- **Bitness**: x64 only for now; ARM64 needs a second build if ever needed.
