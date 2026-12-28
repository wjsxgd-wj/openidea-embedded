# External project templates

New-project files are rendered from **external template packs**, not hardcoded in
the plugin or Agent. Agent only scans/reads the files; the plugin validates and
writes the rendered output into the project after user confirmation.

## Where Agent looks for template packs

Directories are scanned in this order (the first pack with a given `id` wins):

1. Paths passed in a request's `template_dirs` array (used by tools/tests).
2. `OPENIDEA_EMBEDDED_TEMPLATE_DIRS` (`;`-separated on Windows, `:` on Unix).
3. `<project>/.openidea/embedded-templates/` — project-local templates.
4. User template directory:
   - Windows: `%APPDATA%\openidea-embedded\templates\`
   - Linux: `$XDG_CONFIG_HOME/openidea-embedded/templates/` or `~/.config/openidea-embedded/templates/`
   - macOS: `~/Library/Application Support/openidea-embedded/templates/`
5. `templates/` next to `openidea-embedded-agent.exe` (the local installer syncs
   this repository's `templates/` there).

Each immediate subdirectory containing a `template.json` is one template pack.
Add or edit packs, then click **刷新** next to the Template selector in the
new-project form.

## Pack format

```text
templates/<id>/
  template.json          # required manifest
  CMakeLists.txt         # files listed by manifest (relative paths)
  ...
```

Example manifest:

```json
{
  "schema": 1,
  "id": "generic-cortex-m",
  "name": "Generic Cortex-M minimal project",
  "description": "Generic Cortex-M CMake project ...",
  "core_family": "arm",
  "cores": [
    { "id": "cortex-m0", "label": "Cortex-M0" },
    { "id": "cortex-m4", "label": "Cortex-M4" }
  ],
  "default_core": "cortex-m4",
  "variables": { "target_desc": "Cortex-M" },
  "files": [
    "CMakeLists.txt",
    "CMakePresets.json",
    "cmake/arm-gcc.cmake",
    "linker.ld",
    "startup/startup.s",
    "src/main.c"
  ]
}
```

Supported manifest fields:

- `schema`: `1` (only schema currently supported).
- `id`: letters, digits, `_`, `-`, `.`; first pack with this id wins.
- `name` / `description`: shown in the new-project Template selector/info line.
- `core_family`: toolchain family written to `ProjectConfig.toolchain_family`
  (for example `arm` or `riscv`; arbitrary strings are allowed for new families).
- `cores`: non-empty array of `{ "id": "...", "label": "..." }` (strings are
  also accepted as both id/label). The onboarding Core dropdown is populated
  from the selected template; adding a core here needs no plugin/Agent rebuild.
- `default_core`: optional; must be one of `cores` when present.
- `variables`: optional string/number/bool map; values are available as
  `{{name}}` placeholders (for example `arch`, `abi`, `target_desc`).
- `files`: relative paths inside the pack. Each file is read as UTF-8 (max
  2 MiB/file, 8 MiB/pack). Absolute paths and `..` are rejected.
- The plugin automatically writes `.openidea/settings.toml` (`enabledPresets = ["Debug"]`,
  `activeProfile = "Debug"`) into every generated project because OpenIDEA's native
  CMake integration needs the generated Debug preset enabled. Template packs must not
  carry this file; if a pack includes a copy, the plugin replaces it with the canonical one.

## Placeholders

Every template file is rendered with single-pass `{{name}}` replacement
(unknown placeholders are rejected). Available placeholders:

- Manifest `variables` entries, e.g. `{{arch}}`, `{{abi}}`, `{{target_desc}}`.
- `{{project_name}}` (sanitized project name), `{{core}}`, `{{core_family}}`.
- `{{flash_start}}`, `{{flash_size}}`, `{{flash_size_hex}}`,
  `{{ram_start}}`, `{{ram_size}}`, `{{ram_size_hex}}`.
- `{{chip}}`, `{{device}}`, `{{jlink_device}}`, `{{probe_rs_chip}}`.
- `{{elf_file}}`, `{{template_id}}`, `{{template_name}}`.

Included packs:

- `generic-cortex-m/` — Cortex-M minimal CMake project (ARM GCC, `cmake/arm-gcc.cmake`).
- `generic-riscv32/` — RISC-V RV32IMAC minimal project (`cmake/riscv-gcc.cmake`).
- `generic-riscv64/` — RISC-V RV64IMAC minimal project (`cmake/riscv-gcc.cmake`).

These are generic startup/linker skeletons only; they intentionally contain no
board peripherals, vendor SDK, or MCU-specific memory map. Add your own pack for
a board/RTOS template and select it in the new-project form.
