# Embedded probe-rs target descriptions

`HC32F460-Series.yaml` is embedded in the Agent binary so HC32F460 projects can
use probe-rs without copying a chip description YAML into every project.

- Source: `probe-rs/probe-rs`, `probe-rs/targets/HC32F460-Series.yaml` (master)
- Covers all HC32F460 variants (256 KB and 512 KB flash, 188 KB system SRAM +
  4 KB retention SRAM) with the flash algorithms embedded in the description.
- See the upstream probe-rs repository for its license and target definition
  format. The Agent writes this description to a cache file under the system
  temp directory (`openidea-embedded-targets/`) only when a probe-rs command
  needs it; user-configured `probe_rs_chip_yaml` always takes precedence.
