# driverd

BORUIX's **driver auto-load daemon**: it scans the installed drivers, starts a driver process for each device they serve, and restarts them after a crash.

[简体中文](README.md)

## What it does

```
[driverd] scanned /modules: 3 driver(s)
[driverd] started driver "mynet" for device pci-ethernet-00-03-0
```

| When | Behaviour |
| --- | --- |
| Boot | Scan the driver directory, resolve each driver's declared devices to ones that really exist, and start the corresponding driver process |
| A new device arrives | If some driver's declaration matches it, start that driver automatically |
| A driver exits or crashes | Reap it and **restart it automatically** |

Drivers are started in **resident mode**, claiming their device and holding the claim.

## Why it can restart after a crash

When a driver process disappears, its claim on the device is **automatically isolated** by the kernel — the device returns to an available state. So restarting is not merely "start the process again": the device itself really was released and the new process can claim it afresh.

Restarts carry a **backoff**, so a driver that crashes repeatedly does not spiral into endless restarts.

## Honest contract

Loading and enumeration go by **real reads**; claim state is **verified** through the interface; restarts go by **real reaping**.

One discipline in the design: **never claim "taken over" falsely**. To declare a device served, a process must genuinely be serving it.

## Building

```bash
cargo build --release
```

Started by the system init process at boot, then resident.

## Layout

```
driverd/
├── Cargo.toml    # package definition
├── build.rs      # injects the linker script
├── linker.ld     # user-space section layout
└── src/
    └── main.rs   # driver scanning, starting, and restarting
```

## Related projects

- [`libsys`](https://github.com/BRX-Boruix/libsys) — provides the device and driver management interfaces
- [`userdrv`](https://github.com/BRX-Boruix/userdrv) — the user-space driver template (what resident mode loads)
- [`volumed`](https://github.com/BRX-Boruix/volumed) — a resident daemon of the same shape
- [`init`](https://github.com/BRX-Boruix/init) — starts this daemon

## License

MIT License, copyright Yang Borui. See [LICENSE](LICENSE).
