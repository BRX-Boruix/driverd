//! BORUIX `driverd`：运行时驱动自动装载守护进程（ADR-037 决策 4，runtime-driver.md
//! P2-1 / P2-2）。
//!
//! 长驻后台进程（volumed 式，init 启动拉起）：开机扫描 /modules 的 manifest，把每个
//! 驱动的 binds（具体设备名或通配类别，如 "pci-vga-*"）解析到 /devices/list 中真实
//! 注册且未被认领的设备，exec_path spawn 该驱动 ELF 并让其以**长驻模式**认领设备
//! （argv = "resident:<dev>"，userdrv 认得此前缀，认领后保持不释放）。随后阻塞监听
//! 设备拓扑事件（next_device_event_wait，interrupt-to-futex）：新设备到达满足某驱动
//! binds 时自动拉起；驱动退出/崩溃/SIGKILL（内核 uio_on_process_exit 自动隔离其认领）
//! 后，driverd 收尸并自动重拉（P2-2，带崩溃退避防忙转）。
//!
//! 诚实契约：装载/枚举以 /devices/list 与 /modules 真实读写为准；认领状态经
//! driver_query 的 uio_claimed 核实；重拉以真实 reap 为准，绝不伪报"已接管"。

#![no_std]
#![no_main]
extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use libsys::*;

/// 一个被 driverd 接管（应有一个驱动进程服务）的 (驱动, 设备)。
struct Served {
    driver: String,
    device: String,
    pid: u64,           // 当前驱动进程 pid；0 = 暂无存活（待重拉）
    spawn_ns: u64,      // 最近一次 spawn 时刻（now()，纳秒）
    crash_streak: u32,  // 连续快速死亡计数（崩溃退避）
}

/// 驱动进程跑满这么久（稳定存活）后再退出视为"正常重载"而非崩溃循环，重置退避计数。
const STABLE_NS: u64 = 10_000_000_000; // 10s
/// 周期对账间隔 = 新设备/新装驱动发现 + 收尸/重拉延迟上界（有界休眠，不忙转）。
const RECONCILE_INTERVAL_NS: u64 = 500_000_000; // 500ms

fn log(msg: &[u8]) { let _ = write(STDOUT, b"[driverd] "); let _ = write(STDOUT, msg); let _ = write(STDOUT, b"\n"); }
fn logf(args: core::fmt::Arguments) { let s = alloc::format!("{}", args); log(s.as_bytes()); }

/// 读 manifest.json 的 binds 数组（可多条）。失败返回空。
fn manifest_binds(driver: &str) -> Vec<String> {
    let path = alloc::format!("/modules/{driver}/manifest.json");
    let mut out = Vec::new();
    let Ok(bytes) = read_to_end(&path) else { return out; };
    let Ok(text) = core::str::from_utf8(&bytes) else { return out; };
    let mut parser = libsys::json::JsonParser::new(text);
    let Ok(val) = parser.parse() else { return out; };
    if let libsys::json::JsonValue::Object(fields) = val {
        for (k, v) in fields { if k == "binds" {
            if let libsys::json::JsonValue::Array(arr) = v { for it in arr {
                if let libsys::json::JsonValue::String(s) = it { out.push(s); }
            } }
        } }
    }
    out
}

/// 枚举 /devices/list 中真实存在的设备名（读真值）。
fn device_names() -> Vec<String> {
    let mut out = Vec::new();
    let Ok(list) = read_to_end("/devices/list") else { return out; };
    let Ok(text) = core::str::from_utf8(&list) else { return out; };
    let mut parser = libsys::json::JsonParser::new(text);
    let Ok(val) = parser.parse() else { return out; };
    if let libsys::json::JsonValue::Array(items) = val {
        for it in items { if let libsys::json::JsonValue::Object(fields) = it {
            for (k, v) in fields { if k == "name" {
                if let libsys::json::JsonValue::String(s) = v { out.push(s); }
            } }
        } }
    }
    out
}

/// 设备是否已被 UIO 认领（driver_query 的 uio_claimed 真值；查询失败当未认领，宁缺勿谎）。
fn device_claimed(dev: &str) -> bool {
    match driver_query(dev) {
        Ok(json) => {
            let mut parser = libsys::json::JsonParser::new(json.as_str());
            if let Ok(libsys::json::JsonValue::Object(fields)) = parser.parse() {
                for (k, v) in fields { if k == "uio_claimed" {
                    if let libsys::json::JsonValue::Bool(b) = v { return b; }
                } }
            }
            false
        }
        Err(_) => false,
    }
}

/// binds 条目匹配设备？具体名等值 / 尾 "*" 前缀匹配。
fn bind_matches(bind: &str, dev: &str) -> bool {
    let bb = bind.as_bytes();
    if bb.last() == Some(&b'*') { return dev.as_bytes().starts_with(&bb[..bb.len() - 1]); }
    bind == dev
}

/// spawn 驱动认领设备（长驻模式）。返回 pid，失败 None。
fn spawn_driver(driver: &str, dev: &str) -> Option<u64> {
    let elf = alloc::format!("/modules/{driver}/driver.elf");
    let cmd = alloc::format!("resident:{dev}");
    match exec_path(&elf, cmd.as_bytes()) {
        Ok(pid) => { logf(format_args!("spawned {driver} -> {dev} (pid {pid}, resident)")); Some(pid) }
        Err(e) => { logf(format_args!("spawn {driver} -> {dev} failed: {e:?}")); None }
    }
}

/// 崩溃退避时长（指数，上限 8s）：streak=1 → 1s，2 → 2s，3 → 4s，4+ → 8s。
fn backoff_ns(streak: u32) -> u64 {
    let n = if streak >= 4 { 8u64 } else { 1u64 << (streak.saturating_sub(1)) };
    n * 1_000_000_000
}
/// 枚举 /modules 下已安装驱动目录名（真实读目录，跳过 . / ..）。
fn installed_drivers() -> Vec<String> {
    let mut out = Vec::new();
    let Ok(entries) = read_dir("/modules") else { return out; };
    for e in entries {
        if e.name == "." || e.name == ".." { continue; }
        if e.node_type == "dir" { out.push(e.name); }
    }
    out
}

/// 对已退出（被 reap）的 served 驱动做 P2-2 自动重拉，带崩溃退避。
/// 返回本轮实际重拉数。
fn respawn_dead(served: &mut Vec<Served>) -> u32 {
    let t = now();
    let mut respawned = 0u32;
    let mut i = 0;
    while i < served.len() {
        let alive = served[i].pid != 0;
        if !alive {
            // 退避：距上次 spawn 不足 backoff → 尚未到重拉时机，继续等。
            let waited = t.saturating_sub(served[i].spawn_ns);
            if waited < backoff_ns(served[i].crash_streak) {
                i += 1;
                continue;
            }
            let drv = served[i].driver.clone();
            let dev = served[i].device.clone();
            let streak = served[i].crash_streak;
            if let Some(pid) = spawn_driver(&drv, &dev) {
                served[i].pid = pid;
                served[i].spawn_ns = now();
                served[i].crash_streak = streak; // 保持：若又立刻死，继续叠加
                logf(format_args!("auto-reloaded {drv} -> {dev} (pid {pid}) after exit (P2-2)"));
                respawned += 1;
            } else {
                // spawn 失败：退避延长，避免忙转重试。
                served[i].crash_streak = served[i].crash_streak.saturating_add(1);
                served[i].spawn_ns = now();
            }
        }
        i += 1;
    }
    respawned
}

/// 对账一轮：
///  1. waitpid_any 收尸已退出的驱动子进程 → 对应 served 置 pid=0（待重拉）；若该进程
///     "稳定存活" 够久才退（健康重载），重置崩溃计数；否则崩溃叠加（退避）。
///  2. respawn_dead 对 pid=0 的按退避重拉（P2-2）。
///  3. 扫描 /modules 驱动 + /devices/list 设备，补 spawn 尚未接管且未认领的 (驱动,设备)
///     （P2-1 自动装载；新装驱动/新设备由周期对账循环每次唤醒触发本函数发现）。
fn reconcile(served: &mut Vec<Served>) {
    let t = now();
    // 1. 收尸（waitpid_any 非阻塞轮询，WouldBlock/NotFound 即无子进程可收）。
    loop {
        match waitpid_any() {
            Ok(wr) => {
                let pos = served.iter().position(|s| s.pid != 0 && s.pid == wr.pid);
                match pos {
                    Some(i) => {
                        // 先记下存活时长决定是否重置崩溃计数。
                        let lived = t.saturating_sub(served[i].spawn_ns);
                        let drv = served[i].driver.clone();
                        let dev = served[i].device.clone();
                        if lived >= STABLE_NS {
                            served[i].crash_streak = 0; // 健康运行后退出 = 正常重载
                        } else {
                            served[i].crash_streak = served[i].crash_streak.saturating_add(1);
                        }
                        served[i].pid = 0; // 标记待重拉
                        logf(format_args!("driver {drv} for {dev} exited code={} (lived {}ms)", wr.code, lived / 1_000_000));
                    }
                    None => { /* 非 driverd spawn 的孤儿，收尸即可 */ }
                }
            }
            Err(_) => break,
        }
    }
    // 2. P2-2 自动重拉。
    respawn_dead(served);
    // 3. 补齐未接管匹配（P2-1 自动装载 / 新设备）。
    let drivers = installed_drivers();
    let devices = device_names();
    for d in &drivers {
        let binds = manifest_binds(d);
        for bind in binds {
            for dev in &devices {
                if !bind_matches(&bind, dev) { continue; }
                // 已在追（无论存活与否）→ 跳过（已接管/待重拉，不该重复 spawn）。
                if served.iter().any(|s| s.driver == *d && s.device == *dev) { continue; }
                if device_claimed(dev) {
                    logf(format_args!("skip {d}->{dev}: already UIO-claimed by other"));
                    continue;
                }
                if let Some(pid) = spawn_driver(d, dev) {
                    served.push(Served {
                        driver: d.clone(), device: dev.clone(),
                        pid, spawn_ns: now(), crash_streak: 0,
                    });
                }
            }
        }
    }
}

/// driverd 主流程：初始对账 + 周期对账循环（守护永不退出）。
///
/// **为何不用 `next_device_event_wait`（interrupt-to-futex）**：设备事件通道是
/// **单消费者/单等待者**（kernel `sys_driver_event_next`：`EVENT_WAITER` 唯一登记，
/// 并发第二个等待者即退化为非阻塞）。volumed 已是该通道的既定消费者。若 driverd
/// 也去阻塞等事件，它作为第二等待者拿不到阻塞（立即返回 0/空），上层若按"超时→
/// 对账"处理会退化成**忙转**（实测：单核上把其它 runnable 进程饿死，boot 爬行）。
/// 因此 driverd 改用**有界休眠 + 周期对账**：每次唤醒扫 /modules + /devices 真值、
/// 收尸重拉。新设备/新装驱动的发现延迟 ≤ RECONCILE_INTERVAL，语义与 ADR-030
/// 卷守护最初的周期对账同源（不依赖共享事件通道，不与 volumed 争抢）。
#[unsafe(no_mangle)]
pub extern "C" fn user_main(_argc: isize, _argv: *const *const u8) -> i32 {
    // ---- J-TOKEN-C（ADR-043 决策 2 / ADR-044 落地第三件）：本进程 stdout 只进诊断通道 ----
    //
    // 本程序是 init 在启动链里自动拉起的**守护**，stdout 与用户的 shell 共用同一个
    // sink ⇒ 诊断输出会插进用户正在输入的命令行。接上 `/devices/console-log`
    // （dup2 到 fd 1/2）之后：**串口照收（诊断不断链），屏幕不再被打断**。
    // 策略依据：ADR-043 把「非 owner 输出如何处置」定为用户态策略，本系统选「转日志」
    // ——不选「丢弃」（丢弃等于丢证据，S09）。
    //
    // 失败**非致命**：接不上照常跑（守护功能不依赖 stdout），但如实报一行。
    if libsys::attach_diagnostic_stdout().is_err() {
        let _ = libsys::write(libsys::STDOUT, b"[driverd] WARN: attach_diagnostic_stdout failed\n");
    }
    log(b"driverd starting (ADR-037 P2-1/P2-2 runtime driver auto-loader)");
    let mut served: Vec<Served> = Vec::new();
    // 1. 初始对账：把 /modules 现有声明 + 当前设备自动拉起。
    reconcile(&mut served);
    // 2. 周期对账循环：有界休眠（让出 CPU，不忙转）后全量对账。
    loop {
        let _ = sleep(RECONCILE_INTERVAL_NS);
        reconcile(&mut served);
    }
}

