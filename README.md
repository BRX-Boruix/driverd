# driverd

BORUIX 的驱动装载守护进程：按模块清单与设备清单自动启动驱动，驱动退出后自动重拉。

[English](README.en.md)

由系统初始化进程在启动时拉起，之后常驻运行，无参数。

## 它做什么

```
/modules/<驱动>/manifest.json 的 binds ←匹配→ /devices/list 中的设备
```

- 开机扫描 `/modules` 下每个驱动的清单，把声明的绑定解析到真实存在且未被认领的设备
- 以长驻模式启动对应驱动 ELF，由它认领设备
- 新设备到达、新驱动装入后，在下一次对账时自动匹配并启动
- 驱动进程退出后被自动重拉；崩溃循环按 1、2、4、8 秒退避

## 行为约定

- 绑定规则为具体设备名，或以 `*` 结尾的前缀匹配（如 `pci-vga-*`）
- 已被其他驱动认领的设备跳过，不重复启动
- 驱动存活满 10 秒后退出视为正常重载，重置退避；更快退出按崩溃累计
- 每 500 毫秒对账一轮：收尸、重拉、补匹配

## 已知限制

- 新设备与新驱动的发现延迟上界为一轮对账间隔
- 不卸载已正常运行的驱动，没有热卸载

## 构建

```bash
cargo build --release
```

## 文件结构

```
driverd/
├── Cargo.toml    # 包定义
├── build.rs      # 注入链接脚本
├── linker.ld     # 用户态段布局
└── src/
    └── main.rs   # 清单解析、设备匹配与重拉循环
```

## 相关项目

- [`userdrv`](https://github.com/BRX-Boruix/userdrv) —— 被装载的用户态驱动框架
- [`volumed`](https://github.com/BRX-Boruix/volumed) —— 卷管理守护进程
- [`libsys`](https://github.com/BRX-Boruix/libsys) —— 用户态系统调用封装

## 许可

MIT License，版权归 Yang Borui 所有。详见 [LICENSE](LICENSE)。
