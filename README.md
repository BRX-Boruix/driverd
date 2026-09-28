# driverd

**简体中文** | [English](#english)

BORUIX 的**运行时驱动自动装载守护进程**——开机扫描已安装的驱动，把每个驱动声明能服务的设备
真正连接起来，并在设备热插拔或驱动崩溃后自动恢复。

```
/modules/<驱动>/manifest.json  →  匹配 /devices/list 中的设备  →  spawn 驱动进程
```

`driverd` 是一个**长驻后台进程**，由系统启动时拉起，正常情况下不退出。

---

## 它做什么

驱动程序声明自己"能服务哪些设备"。`driverd` 把这份声明与系统中**真实存在**的设备列表比对，
为匹配上的组合启动对应的驱动进程。

它持续处理三类变化：

| 情况 | 行为 |
| --- | --- |
| 开机 | 扫描已安装驱动与当前设备，启动所有匹配项 |
| 新设备接入 | 发现后自动启动对应驱动 |
| 驱动进程退出或崩溃 | 回收进程并**自动重新拉起** |

## 驱动如何声明自己

每个驱动安装在自己的目录下，用一个清单文件声明它服务的设备：

```
/modules/<驱动名>/manifest.json     ← 声明 binds
/modules/<驱动名>/driver.elf        ← 驱动本体
```

声明中的每一项可以是**具体设备名**（精确匹配），也可以带尾部通配符写成**设备类别**
（如 `pci-vga-*` 表示所有 VGA 类设备）。这样一个驱动可以覆盖一整类硬件。

## 崩溃退避

驱动进程可能因为自身缺陷而反复崩溃。若无限制地立刻重拉，会形成忙转。

`driverd` 因此记录了每个驱动的**连续快速死亡次数**，并按指数退避重拉：1 秒、2 秒、4 秒，
上限 8 秒。

关键判断是"这个驱动是否算稳定"：如果一个驱动**存活超过 10 秒**才退出，那视为正常重载，退避
计数**重置**；如果很快又死，计数累加。这样偶发的正常重启不会让退避越滚越长。

## 为什么不等待设备事件

这是一个值得说明的设计决策。

系统里存在一个设备拓扑事件通道，直觉上 `driverd` 应该阻塞等待它，有事件时再响应。**但它没
有这样做**，而是采用**固定间隔（500 毫秒）的周期性对账**。

原因：那个事件通道是**单消费者**的——只允许一个等待者。音量守护进程已经是该通道的既定消费
者。如果 `driverd` 也去阻塞等待，它作为第二个等待者**根本不会真正阻塞**，而是立即返回空结果；
上层若按"超时→对账"处理，就会退化成忙转——实测中这会饿死其他进程，使系统启动变得极慢。

所以 `driverd` 选择不争抢那个通道，改用有界休眠加周期对账。代价是新设备被发现的时间最多
延迟一个对账周期，换来的是不与另一个守护进程冲突。

## 诚实性

装载与设备枚举都以**真实的文件读写**为准——读取真实的清单文件、真实的设备列表、真实的认领
状态。驱动是否被重拉也以**真实的进程回收结果**为准，绝不虚报"已接管"。

判断某设备是否已被别的驱动认领时，会向内核查询真实状态；查询失败一律按"未认领"处理——宁可
重复检查，也不谎报状态。

## 构建

```bash
cargo build --release
```

编译产物部署为 BORUIX 系统中的用户态程序，由系统启动流程拉起。

## 文件结构

```
driverd/
├── Cargo.toml    # 包定义
├── build.rs      # 注入链接脚本
├── linker.ld     # 用户态段布局
└── src/
    └── main.rs   # 程序本体
```

## 相关项目

- [`libsys`](https://github.com/BRX-Boruix/libsys) —— 用户态系统调用封装

## 许可

MIT License，版权归 Yang Borui 所有。详见 [LICENSE](LICENSE)。

---

# English

[简体中文](#driverd) | **English**

BORUIX's **runtime driver auto-loader daemon** — it scans installed drivers at boot, actually
connects each driver to the devices it declares it can serve, and recovers automatically after
hotplug or a driver crash.

```
/modules/<driver>/manifest.json  →  match devices in /devices/list  →  spawn the driver process
```

`driverd` is a **long-running background process**, started by the boot sequence and not exiting
under normal operation.

---

## What it does

A driver declares which devices it can serve. `driverd` compares that declaration against the list
of devices that **actually exist** in the system and starts the corresponding driver process for
each matching pair.

It continuously handles three kinds of change:

| Situation | Behaviour |
| --- | --- |
| Boot | Scans installed drivers and current devices, starting every match |
| A new device appears | Starts the corresponding driver once it is noticed |
| A driver process exits or crashes | Reaps it and **automatically starts it again** |

## How a driver declares itself

Each driver is installed in its own directory with a manifest declaring the devices it serves:

```
/modules/<driver-name>/manifest.json     ← declares binds
/modules/<driver-name>/driver.elf        ← the driver itself
```

Each entry may be a **specific device name** (an exact match) or a **device class** written with a
trailing wildcard (such as `pci-vga-*` for all VGA-class devices). That lets one driver cover a
whole category of hardware.

## Crash backoff

A driver process may crash repeatedly because of its own defects. Relaunching it immediately and
without limit would become a busy loop.

`driverd` therefore tracks each driver's **consecutive rapid deaths** and relaunches with
exponential backoff: 1 second, 2 seconds, 4 seconds, capped at 8.

The key judgement is whether a driver counts as **stable**: if it ran for **more than 10 seconds**
before exiting, that is treated as a normal reload and the backoff count is **reset**; if it dies
again quickly, the count accumulates. This keeps an occasional legitimate restart from ratcheting
the backoff ever higher.

## Why it does not wait on device events

This is a design decision worth explaining.

The system has a device-topology event channel, and the intuition is that `driverd` should block on
it and react as events arrive. **It does not.** Instead it performs a **fixed-interval (500 ms)
periodic reconciliation**.

The reason: that event channel is **single-consumer** — only one waiter is permitted. The volume
daemon is already its established consumer. If `driverd` also blocked on it, as the second waiter it
**would never actually block**, returning empty results immediately; code that then treated this as
"timed out, so reconcile" would degenerate into a busy loop — and in practice that starves other
processes and makes boot crawl.

So `driverd` chooses not to contend for that channel, using bounded sleep plus periodic
reconciliation instead. The cost is that a new device takes up to one reconciliation interval to be
noticed; what it buys is not colliding with another daemon.

## Honesty

Loading and device enumeration are grounded in **real file reads** — the real manifest files, the
real device list, the real claim state. Whether a driver has been relaunched is likewise grounded in
a **real process reap result**; it never falsely claims a device is taken over.

When determining whether a device is already claimed by another driver, it queries the kernel for
the true state; a failed query is always treated as "not claimed" — better to check again than to
report a false state.

## Building

```bash
cargo build --release
```

The artifact is deployed as a user-space program in a BORUIX system, started by the boot sequence.

## Layout

```
driverd/
├── Cargo.toml    # package definition
├── build.rs      # injects the linker script
├── linker.ld     # user-space section layout
└── src/
    └── main.rs   # the program itself
```

## Related projects

- [`libsys`](https://github.com/BRX-Boruix/libsys) — the user-space syscall wrapper

## License

MIT License, copyright Yang Borui. See [LICENSE](LICENSE).
