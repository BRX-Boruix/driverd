# driverd

BORUIX's driver loader daemon: starts drivers automatically from module manifests and device lists, and restarts them when they exit.

[简体中文](README.md)

Started by the system init process at boot; runs for the lifetime of the system. Takes no arguments.

## What it does

```
binds from /modules/<driver>/manifest.json ←match→ devices in /devices/list
```

- At boot it scans each driver manifest under `/modules` and resolves declared bindings to real, unclaimed devices
- It starts the matching driver ELF in resident mode, letting it claim the device
- When a new device arrives or a new driver is installed, the next reconcile pass matches and starts it
- A driver process that exits is restarted automatically; crash loops back off at 1, 2, 4, 8 seconds

## Behaviour

- A binding is an exact device name or a prefix match ending in `*` (e.g. `pci-vga-*`)
- Devices already claimed by another driver are skipped, never double-started
- A driver that lived at least 10 seconds before exiting counts as a normal reload and resets the backoff; faster exits accumulate as crashes
- One reconcile pass every 500 ms: reap, restart, match

## Known limitations

- Discovery of new devices and drivers is bounded by one reconcile interval
- Running drivers are never unloaded; there is no hot unloading

## Building

```bash
cargo build --release
```

## Repository layout

```
driverd/
├── Cargo.toml    # package manifest
├── build.rs      # injects the linker script
├── linker.ld     # user-space segment layout
└── src/
    └── main.rs   # manifest parsing, device matching, restart loop
```

## Related projects

- [`userdrv`](https://github.com/BRX-Boruix/userdrv) — the user-space driver framework being loaded
- [`volumed`](https://github.com/BRX-Boruix/volumed) — the volume daemon
- [`libsys`](https://github.com/BRX-Boruix/libsys) — user-space system call wrappers

## License

MIT License, copyright Yang Borui. See [LICENSE](LICENSE).
