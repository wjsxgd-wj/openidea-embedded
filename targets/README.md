# External target packs

MCU target data is loaded at runtime from external **target packs**. Agent
contains no built-in MCU catalogue — only the generic loader and probe-rs YAML
parser. Adding or changing a chip family means editing/adding pack files, not
rebuilding or repackaging Agent or the plugin.

## Where Agent looks for packs

Directories are scanned in this order (the first pack with a given `id` wins):

1. Paths passed in a request's `pack_dirs` array (used by tests/tools).
2. `OPENIDEA_EMBEDDED_TARGET_DIRS` (`;`-separated on Windows, `:` on Unix).
3. `<project>/.openidea/embedded-targets/` — project-local packs.
4. User target directory:
   - Windows: `%APPDATA%\openidea-embedded\targets\`
   - Linux: `$XDG_CONFIG_HOME/openidea-embedded/targets/` or `~/.config/openidea-embedded/targets/`
   - macOS: `~/Library/Application Support/openidea-embedded/targets/`
5. `targets/` next to `openidea-embedded-agent.exe` (the local installer syncs
   this repository's `targets/` there).

Each immediate subdirectory containing a `target.json` is one pack. Drop a new
folder in, then click **Config → 刷新目标**; no restart or rebuild is needed.
Loaded pack names and directories are shown in Config under **Debug · backend**.

## Pack format

```text
targets/<id>/
  target.json            # required manifest
  <family>.yaml          # probe-rs chip description (optional but needed for probe-rs)
```

Minimal `target.json` (schema 1):

```json
{
  "schema": 1,
  "id": "my_family",
  "name": "My MCU Series",
  "vendor": "Vendor",
  "probe_rs_yaml": "MyFamily-Series.yaml",
  "jlink_devices": {
    "MYCHIP256": "MYCHIPxC",
    "MYCHIP512": "MYCHIPxE"
  }
}
```

Supported manifest schemas: `1` (omitted defaults to 1) and `2`. Schema 2 adds
optional multi-region memory arrays while remaining wire-compatible with
schema 1 packs.

- `probe_rs_yaml` is relative to the pack directory. All variants in the YAML
  are discovered with their core, Flash and RAM ranges; `probe_rs_chip` defaults
  to the variant name. When selecting a target, Agent automatically passes this
  YAML to probe-rs (`--chip-description-path`) for flash and `probe-rs gdb`.
  A manually configured `probe_rs_chip_yaml` still takes precedence.
- `jlink_devices` maps probe-rs variant names to J-Link device names. Variants
  not present in the map use their own name as the J-Link device name.
- Optional `jlink_defaults` maps an ambiguous J-Link device name (one shared by
  several variants) to the preferred probe-rs variant name. Without this map,
  the plugin only auto-maps a J-Link device when exactly one variant matches;
  otherwise it leaves the user's value untouched and reports an error instead of
  silently guessing a different chip. Example:
  `"jlink_defaults": { "MYCHIPxE": "MYCHIPLQFP100" }`.
- Optional `variants` array can override any field or add a chip that is not in
  the YAML. Supported fields: `name`, `core`, `flashStart`, `flashSize`,
  `ramStart`, `ramSize`, `flashRegions`, `ramRegions` (region arrays require
  schema 2), `jlinkDevice`, `probeRsChip`.

Example override:

```json
"variants": [
  {
    "name": "MYCHIP512",
    "core": "cortex-m4",
    "flashStart": "0x08000000",
    "flashSize": 524288,
    "ramStart": "0x20000000",
    "ramSize": 131072,
    "jlinkDevice": "MYCHIPxE"
  }
]
```

## Multi-region memory (schema 2)

Every loaded target exposes `flashRegions` and `ramRegions` arrays in
`device.list`, even for schema 1 packs (derived from the scalar layout). Each
entry is `{ "name": "IROM1", "start": "0x08000000", "size": 524288 }`.

Schema 2 manifests may define or override regions explicitly in `variants[]`:

```json
{
  "schema": 2,
  "id": "dual_bank",
  "variants": [
    {
      "name": "DUAL1024",
      "core": "cortex-m4",
      "flashRegions": [
        { "name": "BANK1", "start": "0x08000000", "size": 524288 },
        { "name": "BANK2", "start": "0x08080000", "size": 524288 }
      ],
      "ramRegions": [
        { "name": "SRAM1", "start": "0x20000000", "size": 131072 },
        { "name": "SRAM2", "start": "0x30000000", "size": 65536 }
      ]
    }
  ]
}
```

Rules and compatibility:

- `flashRegions` / `ramRegions` are non-empty arrays; each item needs `start`
  (number or `0x...` string) and `size`, plus optional `name` (defaults to
  `Flash1`, `RAM1`, ...). Missing/zeroed/invalid fields, address overflow,
  overlapping regions within one memory type, and schema 1 packs using region
  arrays are rejected with a pack warning (the pack is skipped, other packs
  keep loading).
- Region 0 is the primary region. `flashStart`/`flashSize` and
  `ramStart`/`ramSize` mirror region 0 for legacy consumers; when both scalar
  fields and a region array are supplied they must agree. Scalar-only overrides
  update region 0 in place.
- The primary Flash region must be >= 1024 bytes and primary RAM >= 256 bytes
  (legacy minimums). Secondary regions only need a positive size, so small OTP
  or backup blocks are representable.
- probe-rs YAML memory maps with multiple entries are parsed into all
  `flashRegions`/`ramRegions` automatically. Example: `HC32F460KETA` exposes
  `IROM1` + `IROM2` and `IRAM1` + `IRAM2`; schema 1 packs such as the bundled
  `hc32f460` and `ciu32l0` keep working unchanged.
- The scaffold wizard still uses the primary Flash/RAM pair; extra regions are
  available in `device.list` for linker scripts or future UI use.

## Included packs

- `base/` — small generic starter pack (14 common Cortex-M boards) that used to
  be compiled into Agent; schema 2 `variants[]` only, editable/replaceable like
  any other pack.
- `hc32f460/` — HC32F460 family (9 variants, 256/512 KB flash). probe-rs YAML
  from `probe-rs/probe-rs` master; J-Link names `HC32F460xC` / `HC32F460xE`.
- `ciu32l0/` — CIU32L0 family from `HED.CIU32L0xx_DFP 1.2.6`, including
  CIU32L051R8Tx/C8Tx/K8Ux/E8Mx plus CIU32L040/L041/L061/L071. J-Link device
  names follow the HED J-Link device package (same as the variant names).

Note: `CIU32L031` is not listed in the public HED CIU32L0 selection table or
the generated DFP target YAML; only CIU32L030 and CIU32F031 were found under
those similar names. Add a dedicated pack once the exact part/pack is
confirmed.
