# External target packs

MCU target data is loaded at runtime from external **target packs**. Agent only
contains the generic loader and a small fallback catalogue; adding a chip family
does not require rebuilding or repackaging Agent or the plugin.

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

Minimal `target.json`:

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
  `ramStart`, `ramSize`, `jlinkDevice`, `probeRsChip`.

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

## Included packs

- `hc32f460/` — HC32F460 family (9 variants, 256/512 KB flash). probe-rs YAML
  from `probe-rs/probe-rs` master; J-Link names `HC32F460xC` / `HC32F460xE`.
- `ciu32l0/` — CIU32L0 family from `HED.CIU32L0xx_DFP 1.2.6`, including
  CIU32L051R8Tx/C8Tx/K8Ux/E8Mx plus CIU32L040/L041/L061/L071. J-Link device
  names follow the HED J-Link device package (same as the variant names).

Note: `CIU32L031` is not listed in the public HED CIU32L0 selection table or
the generated DFP target YAML; only CIU32L030 and CIU32F031 were found under
those similar names. Add a dedicated pack once the exact part/pack is
confirmed.
