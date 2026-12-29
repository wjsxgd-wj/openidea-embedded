# OpenIDEA Embedded bundle installation

This archive contains everything needed to install OpenIDEA Embedded manually:

```text
openidea-embedded-agent-windows-x86_64.exe   (or openidea-embedded-agent-linux-x86_64)
wjsxgd.embedded-<version>.oiplugin           (plugin package)
targets/                                     (external target packs)
templates/                                   (external project templates)
INSTALL.md
```

The Agent, `targets/` and `templates/` must stay in the same folder. The plugin
reads target and template packs from external folders; it does not download
them over the network.

## Windows

1. Extract the whole archive to a permanent folder, for example
   `D:\armtools\openideaEmbeded\`.

   The folder must contain:

   ```text
   D:\armtools\openideaEmbeded\
   ├─ openidea-embedded-agent-windows-x86_64.exe
   ├─ wjsxgd.embedded-<version>.oiplugin
   ├─ targets\
   └─ templates\
   ```

2. In OpenIDEA open **Settings > Plugins**, use **Install from package file...**
   and select `wjsxgd.embedded-<version>.oiplugin`.

3. Open the plugin permissions and select the Agent executable from this folder
   for `process:openidea-embedded-agent`. OpenIDEA pins the executable path and
   hash. If you replace the Agent later, re-select the new executable.

4. Open the **Embedded** tool window.

   - Target profiles load from `targets\` next to the Agent. If the list is
     empty, click **Refresh targets** in **Config > Debug**.
   - Project templates load from `templates\` next to the Agent. If the list is
     empty, click **Refresh** in the **New project** card.

## Linux

1. Extract the whole archive to a permanent folder, for example
   `~/openidea-embedded/`.
2. Make the Agent executable if needed:

   ```sh
   chmod +x ~/openidea-embedded/openidea-embedded-agent-linux-x86_64
   ```

3. Install `wjsxgd.embedded-<version>.oiplugin` from **Settings > Plugins** and
   select the Linux Agent from that folder for `process:openidea-embedded-agent`.
4. Open the **Embedded** tool window and refresh targets/templates if needed.

## Optional extra packs

To add a new target or template without rebuilding the plugin or Agent:

- Target pack: put a folder containing `target.json` (and optional probe-rs
  YAML) under `targets\<pack-id>\`, then click **Refresh targets**.
- Template pack: put a folder containing `template.json` and its files under
  `templates\<template-id>\`, then click **Refresh**.

The same packs can also be placed in the per-user directories
`%APPDATA%\openidea-embedded\targets` / `%APPDATA%\openidea-embedded\templates`
on Windows, or `~/.config/openidea-embedded/targets` /
`~/.config/openidea-embedded/templates` on Linux.
