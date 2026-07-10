# asic-rs-mcp

Generic [Model Context Protocol](https://modelcontextprotocol.io/) server that exposes the full [`asic-rs`](https://github.com/256foundation/asic-rs) miner management surface to LLM hosts.

This is a thin, typed adapter: no fleet registry, no site policy, no historical storage. Those belong in a downstream wrapper that mounts this server as its backend.

## Inspiration

This project was inspired by [s0kil/asic-rs-mcp](https://github.com/s0kil/asic-rs-mcp), which demonstrated early value in wiring ASIC miners to MCP. **This repository is an entirely new build** — not a fork, revival, or port of that project.

| | s0kil/asic-rs-mcp | crc32/asic-rs-mcp (this repo) |
|---|---|---|
| Base | Built on an earlier asic-rs / rmcp stack | Fresh implementation against asic-rs **0.7.2** and rmcp **2.2** |
| Output | Plain strings | Structured `Json<T>` with MCP `outputSchema` on every tool |
| Tool design | Many single-field getter tools | Selectable data fields, fleet polling, config plane |
| Transport | stdio only | stdio (default); HTTP transport stubbed behind `http` feature |
| Safety | Limited server-side gates | Read-only mode, destructive/firmware/raw gates, CIDR allowlist |
| Telemetry | None | Per-tool spans; optional OTLP export |
| License | MIT | Apache-2.0 (matching asic-rs) |

Credit to s0kil for proving the concept. Architectural decisions here intentionally diverge where the ecosystem has moved on.

## What it does

`asic-rs-mcp` lets an MCP host (Claude Desktop, Cursor, custom agents) discover miners on a network, read telemetry and configuration, and — when explicitly enabled — perform control operations.

Every tool maps to one or two `asic-rs` calls. The server does not interpret miner data, maintain a fleet database, or enforce site-specific operational policy.

### Design principles

1. **Thin, typed adapter** — map MCP tools directly to `asic-rs` APIs.
2. **Capability-honest** — `get_miner` surfaces the full `supports_*` matrix; unsupported operations return structured `{ "error": { "kind": "unsupported", ... } }` instead of opaque failures.
3. **Policy-free but safety-capable** — configurable read-only mode, destructive-operation gates, CIDR allowlist, timeouts, and concurrency caps.
4. **Context economy** — one selectable `get_miner_data` tool instead of dozens of single-field getters; bounded log tails; chip detail opt-in.
5. **Structured everywhere** — rmcp 2.x structured content and JSON Schema on inputs and outputs.
6. **Secrets never transit the model** — credentials live in server config; pool passwords are redacted by default.

## Requirements

- Rust stable (edition 2024) — see [`rust-toolchain.toml`](rust-toolchain.toml)
- Network access from the host running this server to miner VLANs/subnets
- MCP host with stdio transport support (HTTP transport is planned)

Pinned dependency: `asic-rs = 0.7.2` (the 0.7 line moves quickly; version pinning is intentional).

## Quick start

```bash
git clone https://github.com/crc32/asic-rs-mcp.git
cd asic-rs-mcp
cargo build --release
cp config.example.toml config.toml
# edit config.toml with your credentials and allowlist
./target/release/asic-rs-mcp --config config.toml
```

The server speaks MCP over stdio. Point your MCP host at the binary path and pass `--config`.

### Claude Desktop example

```json
{
  "mcpServers": {
    "asic-rs-mcp": {
      "command": "/path/to/asic-rs-mcp/target/release/asic-rs-mcp",
      "args": ["--config", "/path/to/config.toml"]
    }
  }
}
```

Add `"--read-only"` to the args array to force read-only mode regardless of config.

## Tool surface

22 tools in three tiers. Write and gated tools are hidden from `tools/list` when their gates are off.

### Read tier (always available unless host-disabled)

| Tool | Purpose |
|---|---|
| `scan_network` | Scan subnet/range for miners; emits progress notifications |
| `get_miner` | Identify a miner and return device info + capability matrix |
| `listen_for_miners` | Listen for UDP miner announcements |
| `get_miner_data` | Telemetry with optional field include/exclude; chip detail opt-in |
| `get_fleet_data` | Concurrent multi-miner polling with progress notifications |
| `get_miner_config` | Read pools, fan, tuning, scaling, and temperature config |
| `read_miner_logs` | Tail miner logs server-side before returning |

### Write tier (disabled when `gates.read_only = true`)

| Tool | Purpose |
|---|---|
| `restart_miner` | Restart a miner |
| `pause_mining` / `resume_mining` | Pause or resume with optional delay |
| `set_fault_light` | Toggle fault light for physical identification |
| `set_power_limit` | Set power limit in watts |
| `set_tuning_percent` | Set throttle percent (100 = unthrottled) |
| `set_pools_config` | Replace entire pool configuration |
| `set_fan_config` | Auto or manual fan configuration |
| `set_tuning_config` | Tuning target and optional coupled scaling |
| `set_scaling_config` | Scaling configuration |
| `set_temperature_config` | Temperature threshold configuration |

### Gated tier (off by default)

| Tool | Gate | Purpose |
|---|---|---|
| `factory_reset` | `gates.enable_destructive` | Factory reset |
| `change_miner_password` | `gates.enable_destructive` | Change miner password |
| `upgrade_firmware` | `gates.enable_firmware` | Upgrade from staged image in `firmware.image_dir` |
| `raw_api_command` | `gates.enable_raw` | Raw API passthrough escape hatch (stub) |

**Workflow:** call `get_miner` before control or config operations to inspect capabilities. Prefer `get_fleet_data` over sequential `get_miner_data` calls.

## Configuration

See [`config.example.toml`](config.example.toml).

```toml
[credentials.default]
username = "root"
password = "root"

# Optional per-firmware overrides:
# [credentials.firmware.antminer]
# username = "root"
# password_env = "ANTMINER_PASSWORD"

# Optional per-CIDR overrides:
# [[credentials.cidr]]
# cidr = "10.100.0.0/24"
# username = "admin"
# password = "secret"

[gates]
read_only = false
enable_destructive = false   # factory_reset, change_miner_password
enable_firmware = false      # upgrade_firmware
enable_raw = false           # raw_api_command

[targets]
allow = []                   # empty = allow all; set CIDRs to restrict

[limits]
scan_concurrency_max = 512
fleet_concurrency_max = 64
data_timeout_secs = 30
control_timeout_secs = 60
scan_timeout_secs = 300
log_tail_max_lines = 1000
max_power_watts = 10000
listen_duration_max_secs = 300

[output]
show_pool_passwords = false  # redact pool passwords in responses

[cache]
ttl_secs = 600
max_entries = 256
```

### Credential resolution order

Host-specific entry → CIDR match → firmware key → `credentials.default`

Environment variable references (`password_env`, `token_env`) are resolved at startup.

## Structured errors

Tool failures return JSON objects (not thrown MCP errors) with a stable taxonomy:

| `error.kind` | Meaning |
|---|---|
| `unsupported` | Miner firmware does not support the capability |
| `not_found` | Miner not reachable or not identified |
| `timeout` | Operation exceeded configured timeout |
| `connection` | Network or transport failure |
| `auth` | Authentication failed |
| `invalid_input` | Bad tool parameters |
| `gated` | Tool disabled by server configuration |
| `target_denied` | IP outside `targets.allow` |
| `internal` | Unexpected server-side error |

## Telemetry (optional)

Build with the `otel` cargo feature:

```bash
cargo build --release --features otel
```

```toml
[telemetry]
enabled = true
endpoint = "http://127.0.0.1:4317"
sample_ratio = 1.0
service_name = "asic-rs-mcp"
```

Each tool handler emits one span (`mcp.tool`) with frozen fields: `tool`, `ip`, `outcome`, `supported`, `cache_hit`. No tool arguments or results are recorded. When the MCP host sends W3C `traceparent` in `_meta` ([SEP-414](https://github.com/modelcontextprotocol/modelcontextprotocol/blob/main/docs/specification/draft/basic/authorization.md)), the tool span attaches as a child of that remote trace.

## Cargo features

| Feature | Default | Description |
|---|---|---|
| `stdio` | yes | MCP over stdin/stdout |
| `http` | no | Streamable HTTP transport (stub) |
| `otel` | no | OTLP trace export |

## Safety

This server is a **capability provider**, not a production safety boundary.

- Running an autonomous agent directly against a write-enabled instance is out of scope for the generic server's threat model.
- Log and message contents are **untrusted miner-supplied data**.
- Destructive, firmware, and raw tools are gated off by default.
- Use `targets.allow` to restrict which subnets the server will touch.
- Use `gates.read_only = true` (or `--read-only`) for monitoring-only deployments.

## Development

```bash
cargo build
cargo test
cargo clippy -- -D warnings
RUST_LOG=info cargo run -- --config config.example.toml
```

### Project layout

```
src/
├── main.rs          # CLI entry, tracing/OTel init
├── server.rs        # MCP tool router (22 tools)
├── config.rs        # TOML configuration model
├── auth.rs          # Credential resolution
├── cache.rs         # Miner handle cache (TTL + LRU)
├── error.rs         # Structured error taxonomy
├── telemetry.rs     # Per-tool span instrumentation
├── output.rs        # MCP output schema wrapper
├── convert.rs       # asic-rs → JSON conversion
└── tools/           # Tool implementations by tier
```

## Roadmap

- [ ] HTTP transport with bearer auth (`http` feature)
- [ ] `raw_api_command` passthrough wiring
- [ ] Live hardware validation and MCP Inspector checklist
- [ ] crates.io publish (`0.0.1`)
- [ ] Upstream schemars contribution for asic-rs types

## Related projects

- [`256foundation/asic-rs`](https://github.com/256foundation/asic-rs) — canonical Rust miner management library
- [`s0kil/asic-rs-mcp`](https://github.com/s0kil/asic-rs-mcp) — early MCP proof-of-concept (inspiration only)
- [`b-rowan/asic-rs-toolkit`](https://github.com/b-rowan/asic-rs-toolkit) — maintainer's Python GUI dashboard (not MCP)

## License

Apache-2.0 — matching [asic-rs](https://github.com/256foundation/asic-rs). See [LICENSE](LICENSE).
