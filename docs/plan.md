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

### Phase 0 — toolchain + spike — DONE
- Installed rustup (must use `cargo.exe` in Git Bash: extensionless `~/.cargo/bin/cargo`
  is a Linux ELF from a shared profile) and VS Build Tools (MSVC 14.44, SDK 10.0.26100).
- Probe handler built, registered, observed on Windows build 26300 with a dummy `.als`.
- **Gate result**: Details pane shows `System.Music.BeatsPerMinute` and the custom
  `Ableton.TrackNames` (via `PreviewDetails` on `SystemFileAssociations\.als`);
  column picker and hover tooltip work; Details tab does not list them (accepted,
  not required). The `System.Keywords` mirror is NOT needed.
- Note: `regsvr32` fails from Git Bash (exit 3) but works from PowerShell; the
  installer calls it from PowerShell.

### Phase 1 — parser (`als-core`) — DONE
- Single-pass scan over the inflated XML; no DOM; 64 MiB cap on inflated bytes;
  gzip magic detection with plain-XML fallback; entity decoding in names.
- Track names are `AudioTrack`, `MidiTrack` and `GroupTrack` only; `ReturnTrack`
  entries are excluded (decided after seeing a real set with 4 returns).
- Tests: 13 unit tests (synthetic Live 11/12 documents, edge cases) plus
  `pistolet_real_fixture_if_present` (skips when the git-ignored fixture is absent).
- Measured: 6.8 ms for a 138 KB / 3.4 MB-XML real Live 12.1 set (release build).

### Phase 2 — handler DLL (`als-handler`)
- COM object, property store, capabilities, cache; `cargo build --release`.

### Phase 3 — properties, schema, installer — DONE
- `ableton.propdesc` for `Ableton.TrackNames` (multi-value string, displayable,
  `canShowInShell`, indexable); `PSRegisterPropertySchema` on install, unregister on uninstall.
- Registration: CLSID key with `InProcServer32` (`ThreadingModel=Apartment`),
  `HKLM\...\PropertySystem\PropertyHandlers\.als` → CLSID.
- Property lists on `HKCR\SystemFileAssociations\.als`:
  - `PreviewDetails = prop:System.ItemNameDisplay;System.Size;System.DateModified;System.Music.BeatsPerMinute;Ableton.TrackNames`
  - `InfoTip = prop:System.Music.BeatsPerMinute;Ableton.TrackNames`
- `SHChangeNotify(SHCNE_ASSOCCHANGED)` at the end of install.
- Scripts: `install/install.ps1` (stops handler hosts, unregisters a copy from a
  different path, copies to `%ProgramFiles%\ableton-scanner`, `regsvr32`,
  restarts Explorer) and `install/uninstall.ps1` (unregisters whichever DLL the
  CLSID points at, removes the install dir). Both verified: install → verify →
  uninstall (no keys/schema/dir left) → install.

### Phase 4 — end-to-end verification — DONE
- `tools/Verify-Handler.ps1`: asserts registry state (PropertyHandlers\.als,
  InprocServer32 path + ThreadingModel, schema, PreviewDetails/InfoTip), shell
  property values on `Pistolet.als`, and the Windows Search index
  (`SYSTEMINDEX` query for a copy in Documents). 11/11 checks pass.
- `tools/Get-ALSProperties.ps1`: reads both properties for one file through the
  shell property system.
- Latency: 6.8 ms per real set (release build, 138 KB gzip / 3.4 MB XML).
- Uninstall leaves no handler keys, schema entry or install directory.

### Windows Search indexing — DONE
- Works out of the box once the handler is registered: the indexer invokes the
  property handler (out-of-process) and stores `System.Music.BeatsPerMinute` and
  `Ableton.TrackNames` in `SYSTEMINDEX`. Verified: `SELECT … FROM SYSTEMINDEX`
  returns 73 and the five track names for a copy of `Pistolet.als`.
- `DllRegisterServer` (`ensure_search_indexing`) makes sure `.als` exists under
  `HKCR` (created bare if missing, e.g. a machine without Live installed) and
  removes any `.als` entry from the indexer's exclusion list
  (`HKLM\SOFTWARE\Microsoft\Windows Search\Gather\Windows\SystemIndex\Extensions\ExtensionList`).
- `install.ps1` restarts the `WSearch` service so the indexer re-crawls.
- Only locations that are in the index are searchable: this machine indexes the
  whole C: drive, so sets on F:/H: are not found in Explorer search until those
  folders are added in Indexing Options → Modify (or the index scope is changed).
- Everything 1.5 (voidtools) also reads properties through the Windows Property
  System: add the `Beats per minute` / `Track names` columns via *Add Column… →
  Show advanced properties*, optionally index the property (Options → Properties)
  for instant search/sort across all NTFS drives. Everything 1.4 has no property
  support.

## Risks

- **Details pane on Win11** (rewritten pane): custom fields may not render. Mitigated
  by the Phase 0 gate; guaranteed surfaces are Details tab + columns + tooltip.
- **Performance**: Explorer calls the handler on its STA thread for every file in a
  Details view; memoized cache plus size cap keeps it bounded.
- **Bitness**: x64 only for now; ARM64 needs a second build if ever needed.
