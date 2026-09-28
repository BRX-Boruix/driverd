# driverd

BORUIX 的**驱动自动装载守护进程**：扫描已安装的驱动，为它们的设备拉起驱动进程，并在驱动崩溃后
自动重拉。

[English](README.en.md)

## 它做什么

```
[driverd] scanned /modules: 3 driver(s)
[driverd] started driver "mynet" for device pci-ethernet-00-03-0
```

| 时机 | 行为 |
| --- | --- |
| 开机 | 扫描驱动目录，把每个驱动声明的设备解到真实存在的设备上，拉起对应驱动进程 |
| 新设备到达 | 若某驱动的声明匹配该设备，自动拉起 |
| 驱动退出或崩溃 | 收尸并**自动重拉** |

驱动被拉起时以**长驻模式**运行，认领设备后保持不释放。

## 崩溃后为什么能重拉

驱动进程消失时，它对设备的认领会被内核**自动隔离**——设备回到可用状态。因此重拉不是"再启动一次
进程"那么简单，而是设备本身确实被释放了，新进程能重新认领。

重拉带有**退避**：驱动如果反复崩溃，不会陷入疯狂重启。

## 诚实契约

装载与枚举以**真实读写**为准；认领状态经接口**核实**；重拉以**真实收尸**为准。

程序设计上的一条纪律：**绝不伪报"已接管"**。宣称某个设备已被服务，就必须真的有一个进程在服务
它。

## 构建

```bash
cargo build --release
```

由系统初始化进程在启动时拉起，之后常驻运行。

## 文件结构

```
driverd/
├── Cargo.toml    # 包定义
├── build.rs      # 注入链接脚本
├── linker.ld     # 用户态段布局
└── src/
    └── main.rs   # 驱动扫描、拉起与重拉
```

## 相关项目

- [`libsys`](https://github.com/BRX-Boruix/libsys) —— 提供设备与驱动管理接口
- [`userdrv`](https://github.com/BRX-Boruix/userdrv) —— 用户态驱动模板（长驻模式的被装载方）
- [`volumed`](https://github.com/BRX-Boruix/volumed) —— 同型的长驻守护进程
- [`init`](https://github.com/BRX-Boruix/init) —— 拉起本守护进程

## 许可

MIT License，版权归 Yang Borui 所有。详见 [LICENSE](LICENSE)。
