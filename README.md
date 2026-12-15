# ableton-scanner

Show the **set BPM** and **track names** of Ableton Live Set (`.als`) files right
in Windows Explorer — Details pane, Details-view columns, hover tooltip — and in
the Windows Search index. Read-only, native, no background process.

A `.als` file is a gzip stream around plain XML. This project is a Windows
**property handler** (a small COM DLL) for the `.als` extension that inflates and
scans the file and exposes two properties to the Windows Property System:

| Property | Type | Value |
|---|---|---|
| `System.Music.BeatsPerMinute` | String (built-in Windows property) | Set tempo from the main track's mixer (`MainTrack` in Live 12, `MasterTrack` in Live 11 and earlier), e.g. `73` |
| `Ableton.TrackNames` | multi-value String (custom property, defined in `handlers/ableton.propdesc`) | Track names in display order: `AudioTrack`, `MidiTrack`, `GroupTrack`; `EffectiveName` with `UserName` fallback; return tracks excluded |

Everything else that reads the Windows Property System gets the values for free.

## What you get

| Surface | Where |
|---|---|
| **Details pane** | Select a `.als` — *Beats per minute* and *Track names* are listed (driven by the `PreviewDetails` list on `SystemFileAssociations\.als`). |
| **Columns** | Details view → right-click a column header → *More…* / *Choose columns* → tick *Beats per minute* and *Track names*. Sorting and grouping work on both. |
| **Tooltip** | Hover over a `.als` file (`InfoTip` property list). |
| **Windows Search** | Once the file is in an indexed location: `System.Music.BeatsPerMinute:73` or `Ableton.TrackNames:Drums` in the Explorer search box. |
| **Everything 1.5** | Reads the same handler through the Windows Property System: *Add Column… → Show advanced properties* → *Beats per minute* / *Track names*. Use *Options → Properties → Add…* to index the property for instant search/sort across all NTFS drives. (Everything 1.4 has no property support.) |

## Requirements

- Windows 10 or 11, x64
- Ableton Live sets to look at (Live 9–12 `.als` files are supported)
- Administrator rights for install / uninstall
- To build: Rust (MSVC toolchain) and Visual Studio Build Tools with the C++
  workload (Windows SDK)

## Install

```powershell
# 1. Build (from the repo root, in any shell)
cargo build --release

# 2. Install — from an elevated PowerShell in the repo root
powershell -ExecutionPolicy Bypass -File install\install.ps1

# 3. Verify (registry, schema, shell values, Windows Search indexing)
powershell -ExecutionPolicy Bypass -File tools\Verify-Handler.ps1
```

`install.ps1` stops the processes that load the handler DLL (Explorer, PowerToys
Peek, preview hosts), copies `als_handler.dll` and `ableton.propdesc` to
`%ProgramFiles%\ableton-scanner\`, registers the COM class, the property handler
for `.als`, the property schema and the property lists via `regsvr32`, restarts
the Windows Search service and Explorer. If a copy is already registered from a
different location (e.g. a dev build), it is unregistered first.

The installer expects the built DLL in `target\x86_64-pc-windows-msvc\release`
(the repo pins that target in `.cargo/config.toml`); pass `-SourceDir` to point
it at any folder containing `als_handler.dll` and `ableton.propdesc`.

### Uninstall

```powershell
# elevated
powershell -ExecutionPolicy Bypass -File install\uninstall.ps1
```

Unregisters whichever DLL the CLSID points at (removing the CLSID keys, the
`PropertyHandlers\.als` entry, the property lists and the schema) and removes
`%ProgramFiles%\ableton-scanner\`. `HKCR\.als` is left alone if Ableton owns it.

## Using it

- **Explorer columns** are per folder: *Details view → right-click a column
  header → More… / Choose columns* and tick *Beats per minute* and *Track names*.
- **Windows Search only searches indexed locations.** On most systems that is the
  C: drive and the user libraries; projects on other drives are not found until
  you add those folders in *Indexing Options → Modify → Add*. Once indexed,
  `System.Music.BeatsPerMinute:73` or `Ableton.TrackNames:Drums` works in the
  Explorer search box. Adding `.als` to the indexer's file types is handled by
  registration; files are re-crawled automatically when the handler is installed.
- **Everything 1.5** is the easier route if your projects live on several
  drives: it indexes filenames on all NTFS drives and reads the properties via
  the same handler on demand (or index them in *Options → Properties*).

## How it works

- **`crates/als-core`** — the parser. Inflates the gzip stream (capped at 64 MiB
  to defeat decompression bombs) and does a single-pass scan over the XML bytes
  with a small element-name stack: no DOM, no intermediate model. Tempo comes
  from the main track's mixer (`MainTrack`/`MasterTrack` → `DeviceChain` →
  `Mixer` → `Tempo` → `Manual@Value`), with a tolerant fallback that ignores
  scene and clip tempos. Track names are the direct `Tracks` children
  (`AudioTrack`, `MidiTrack`, `GroupTrack`), preferring `Name/EffectiveName`
  over `Name/UserName`, with XML entity decoding. Malformed, truncated, oversized
  or non-Live input yields empty metadata — the parser never panics and writes
  nothing. Typical cost: ~7 ms for a 138 KB compressed / 3.4 MB XML set.
- **`crates/als-handler`** — the COM DLL. Implements `IInitializeWithStream`
  (the shell hands it a stream, which let the indexer call it out-of-process in a
  restricted process), `IInitializeWithFile` as a fallback, read-only
  `IPropertyStore`, and `IPropertyStoreCapabilities` (`IsPropertyWritable` →
  `S_FALSE`). The handlers are per-file objects; parsing is lazy on first
  `GetValue` and memoised for the lifetime of the object. No disk cache.
  `DllRegisterServer` / `DllUnregisterServer` own all registry writes, including
  `PreviewDetails` / `InfoTip` property lists on `SystemFileAssociations\.als`
  and making `.als` visible to the Windows Search indexer.
- **`handlers/ableton.propdesc`** — schema for `Ableton.TrackNames`
  (`{9EEA8E2D-845F-425E-B72F-3C097B330F51}`, pid 2, multi-value String,
  `isColumn`, `inInvertedIndex`).

## Repository layout

```
crates/als-core        parser library + unit tests + examples/parse.rs timing tool
crates/als-handler     COM property handler DLL (registration in src/registry.rs)
handlers/ableton.propdesc   custom property schema
install/install.ps1, uninstall.ps1
tools/Verify-Handler.ps1    assertions: registry, schema, shell values, SYSTEMINDEX
tools/Get-ALSProperties.ps1 read both properties for one file
docs/plan.md           design notes, format notes, decisions, phase log
```

## Development

```powershell
cargo test --workspace                    # 14 parser tests + 6 handler tests
cargo clippy --workspace --all-targets
cargo run --release -p als-core --example parse -- path\to\set.als   # prints BPM, tracks, timing
powershell -ExecutionPolicy Bypass -File tools\Get-ALSProperties.ps1 -Path path\to\set.als
powershell -ExecutionPolicy Bypass -File tools\Verify-Handler.ps1 [-SkipSearch]
```

`tests/fixtures/*.als` are git-ignored — drop real sets there to get the
`Pistolet.als`-based checks in `Verify-Handler.ps1` and the parser's fixture test.
The Details tab of the Properties dialog is intentionally not populated; the
Details pane, columns, tooltip and search are.

## Limitations

- Read-only. Property values are derived from the file; nothing is written back.
- Only `.als`. `.asd` (analysis cache), `.alp` (packs) and `.agr` (grooves) are not
  supported, and very old uncompressed sets are accepted only as plain XML.
- `System.Music.BeatsPerMinute` is a String property in the Windows schema, so
  that column sorts lexicographically ("100" < "128" < "96").
- The DLL is unsigned; SmartScreen may warn if you copy a build between machines.
- x64 only; Windows Search entries linger until the indexer re-crawls after an
  uninstall.

## License

MIT — see [LICENSE](LICENSE).
