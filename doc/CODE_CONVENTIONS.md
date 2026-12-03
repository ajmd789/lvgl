# 代码规约（CODE CONVENTIONS）

> 适用：本仓库全部 `src/*.rs`、`src/*.c`、`fonts/*.c`。
> 目的：把 2026-12-02 那次 `unsafe` 审计的结论固化成**可检查**的规则，避免同类问题重复出现。
> 违反硬性规则的 PR 不合并；确需例外，必须在代码里写明 `SAFETY:` / `EXCEPTION:` 理由，并同步更新本文档的例外清单。

---

## 1. 硬性规则

### R1 单文件不超过 400 行

`src/` 下每个文件（含注释、空行）≤ 400 行。超了就是职责没拆开，按第 2 节的模块表拆。

```bash
bash scripts/check-size.sh      # 超限即非 0 退出，CI/提交前必跑
```

当前最长文件 301 行（`fireworks.rs`，其中 34 行是常量表）。

### R2 模块职责固定，不得跨层直连

| 文件 | 只负责 | 禁止 |
|---|---|---|
| `main.rs` | 硬件初始化、主循环时序、工作切换的调度 | 直接调 `lv_*`、直接 `unsafe` |
| `board.rs` | 引脚/几何常量、`rgb565` | 任何状态 |
| `capi.rs` | **唯一**的 LVGL/C FFI 边界 | 任何业务逻辑 |
| `display.rs` | 面板静态 + flush 回调 | 任何 UI 逻辑 |
| `clock.rs` | 时间锚点、日期换算、1 Hz 刷新 | 创建控件 |
| `ui.rs` | 控件树、隐藏/显示、读数上屏 | 碰 `unsafe`（除 `Send` 断言） |
| `fireworks.rs` | 粒子模型 + canvas 渲染 | 碰其它作品的对象 |
| `work.rs` | `Work` 枚举与切换 | 碰 UI |
| `net.rs` | WiFi/DHCP/SNTP 任务 | 碰 UI |
| `temperature.rs` | DHT 读数 HTTP 上报任务 | 碰 UI、碰 LVGL |
| `dht11.rs` | 单总线时序 | 碰 UI |

依赖方向：`main` → 其余；`clock`/`ui` → `capi`；`capi` → 不依赖任何自家业务模块（只依赖 `board` 常量）。
**不允许** `capi` 反向 use `ui`，也不允许两个 UI 模块互相 use。

### R3 `unsafe` 只允许出现在两个文件

```bash
grep -rn "unsafe" src/*.rs     # 只应命中 capi.rs / fireworks.rs / ui.rs
```

当前台账（共 23 处，全部有 `SAFETY:` 注释）：

| 文件 | 数量 | 性质 |
|---|---|---|
| `capi.rs` | 21 | FFI 调用 + 裸指针操作，**每一个都写 `SAFETY:`** |
| `fireworks.rs` | 1 | `unsafe impl Send for CanvasObj`（裸 LVGL 指针放静态） |
| `ui.rs` | 1 | `unsafe impl Send for WorkUi`（同上） |

新增 `unsafe` 前先问三件事：能不能用安全 API 表达？能不能挪进 `capi.rs`？成立的前提能不能用一句话写清楚？三者有任一答不上来就不要写。

### R4 每个 `unsafe` 块必须有 `SAFETY:` 注释

注释写的是**为什么此刻成立**，不是"这里很危险"。例：

```rust
// SAFETY: `c` outlives the call, and lv_label_set_text copies it (LVGL 8.3).
unsafe { cnfont_set_text(obj, c.as_ptr()) }
```

### R5 禁止 `static mut`

共享可变状态一律 `critical_section::Mutex<RefCell<T>>`，并只通过一个访问器读写：

```rust
static FIREWORKS: Mutex<RefCell<Fireworks>> = Mutex::new(RefCell::new(Fireworks::new()));
```

裸 LVGL 指针（`*mut lv_obj_t`）不是 `Send`，要放进静态就必须包一层 newtype 并写 `unsafe impl Send` + SAFETY 说明"只在 LVGL 线程使用、从不真的跨线程移动"。目前只有 `CanvasObj`（fireworks）和 `WorkUi`（ui）两处。

**理由**：`static mut` 的 `&mut` 别名在 Rust 2024 会成为硬错误；当前 5 处已全部清除（原 `FIREWORKS`/`WORK_UI`/`CANVAS`）。

### R6 临界区预算：单次 ≤ 500 µs

`critical_section::with` 期间中断被屏蔽（含 WiFi ISR、RTOS tick）。所以：

- **禁止**在临界区内做 SPI/屏幕传输、`println!`、等待外部事件；
- **禁止**在临界区内调用会再进临界区的函数（`RefCell` 已经借用会 panic）；
- 需要长时间操作时，用"临界区里 `take()` 出资源 → 临界区外操作 → 放回"的模式，见 `display::flush`；
- 需要在临界区里做快照时，只复制小结构（`fireworks::render` 复制 ~1 KB 粒子数组，然后临界区外绘制）。

### R7 FFI 字符串：只允许"调用期间有效"的指针

给 C 传 `&str` 时，**C 侧必须当场拷贝**（`lv_label_set_text` 系）。已核实 `fonts/font_cn.c` 全部是 `lv_label_set_text`。
新增 C 辅助函数若想保存指针（`*_static` 系列），必须改成 Rust 侧持有 `&'static` 数据（`include_bytes!` 那种），并在 `capi.rs` 注释里标注。

`capi.rs` 之外不允许出现 `CString`，不允许出现 `*const c_char`。

### R8 时序敏感驱动：采样段必须关中断，阈值按 µs 判

DHT11 这类单总线协议，"0" 只有 26 µs 高电平、"1" 只有 70 µs，判定余量比一个 WiFi ISR 还短。
规则：

1. 起动脉冲（20 ms）可以不关中断，**采样段（ACK + 40 bit）必须关**；
2. 判读阈值禁止写成"循环次数"或"轮询次数"，必须换算成时间（当前实现仍是 `count > 20`，待改为 `Instant` 差值，见 `dht11.rs` TODO）；
3. 一次采样关中断总时长必须记入第 4 节的预算表，并且**整帧要有时间上限**（`dht11::FRAME_BUDGET` = 6 ms），否则传感器中途失效时每次超时会叠加成十几毫秒的关中断。

### R9 LVGL 单线程

`lv_*`、`lvgl::tick_inc`、`lvgl::task_handler` 只允许在 `main` 的主循环线程调用。
LVGL 事件回调（`Btn::on_event`）在 `task_handler` 内同步执行，因此回调里也只能做轻量状态修改（现在只置一个 `launch_req` 标志）。
**不允许**在 embassy 任务（`net.rs`）里碰 UI；需要跨任务通知时用 `Mutex<RefCell<_>>` 里的标志位，由主循环消费。

### R11 大缓冲禁止放 `.bss`（它会直接吃掉主线程栈）

主线程栈不是一个固定大小，而是 **RWDATA 里 `.bss` 之后剩下的全部空间**（esp-hal `ld/sections/stack.x`：`_stack_start = ORIGIN(RWDATA) + LENGTH(RWDATA)`）。
所以往 `.bss` 里塞 18.7 KB 静态数组，等于把主栈从 ~85 KB 削到 ~66 KB。

实测后果（2026-12-03）：加了 TLS 静态缓冲后，开机 WiFi 连接阶段直接 `InstrError`，PC 落在堆数组地址上 —— 栈溢出踩穿 `_stack_end` 进了堆。

规则：
- 单个 > 1 KB 的缓冲一律 `Box::leak(vec![0u8; N])` 或其它堆分配，不要 `static [u8; N]`；
- 加完大对象后必须用 `xtensa-esp32s3-elf-nm` 核对栈大小：
  `nm target/.../gc9a01-esp32s3 | grep -E " _stack_start$| _stack_end$"`，差值即为栈，**不得低于 80 KB**；
- 也可以 `println!("{}", esp_alloc::HEAP.free())` 观察堆余量（当前约 52 KB）。

### R10 no_std 里 panic = 复位

任何一处 `panic!`/越界索引/`unwrap()` 都表现为"黑屏重启"，现场无法调试。因此：

- 外部输入（LVGL 传进来的 `area`、烧进 flash 的图集 pack）必须先校验再用；
- `slice[..n]` 前先判 `n <= len`；
- 只在"启动期不可能失败"的地方用 `expect()`（如 `UI not built`），并保证调用顺序。

---

## 2. 预算表（改代码前先看这张表）

| 资源 | 预算 | 当前占用 | 备注 |
|---|---|---|---|
| 堆 | 112 KB + 64 KB(reclaimed) = 176 KB | canvas 57.6 KB + TLS 18.7 KB + SPI 4 KB + LVGL + WiFi，余 ~52 KB | `Box::leak` 的几块是永久的；OOM = 复位 |
| 主线程栈 | ≥ 80 KB（`.bss` 之后剩余） | ~84.5 KB | 见 R11，加静态缓冲会直接吃掉它 |
| 关中断时长/次 | ≤ 500 µs | flush 0 µs；DHT 采样 ~4 ms（上限 6.6 ms） | DHT 是唯一例外：4 ms / 2 s = 0.2%，超时由 `FRAME_BUDGET` 兜住 |
| 单帧 flush | ≤ 4 ms | 240×40 px @40 MHz ≈ 3.9 ms | 中断必须开着 |
| 主循环周期 | 16 ms | 16 ms + flush + DHT | DHT 读一次阻塞 ~25 ms，会拖慢 2 帧 |
| 文件行数 | 400 | 最多 301 | `scripts/check-size.sh` |

---

## 3. 已知隐式不变量（改动前必须逐条确认仍成立）

1. **LVGL 只在主循环线程被访问**（R9）。
2. **lvgl-rs 的控件包装器 drop 时不删除 C 对象** —— `Display` 除外（它有 `Drop`，所以要 `mem::forget`）。
   `fireworks::init` 里 `Canvas` 用完即 drop，靠的就是这条。若升级 lvgl 版本，必须重新确认。
3. **`lv_label_set_text` 拷贝字符串**（R7）。
4. **`dial.rgb565` 与 `design/solstice/draw.py` 布局严格同步**：12 字节记录 + 像素块，无运行时校验，不同步会读错 flash 区间（乱码/黑块，不报错）。
5. **`PANEL` 的 `None` 窗口不可观测**：只有 `display::flush` 访问它，而 LVGL 不会重入 flush。

---

## 4. 构建与验收

```bash
# macOS（.cargo/config.toml 里是 Windows 路径，必须 shell 覆盖）
export ESP="$HOME/.rustup/toolchains/esp"
export GCC="$ESP/xtensa-esp-elf/esp-16.1.0_20260609/xtensa-esp-elf"
export CLANG="$ESP/xtensa-esp32-elf-clang/esp-21.1.3_20260408/esp-clang"
export PATH="$GCC/bin:$PATH"
export LIBCLANG_PATH="$CLANG/lib"
export BINDGEN_EXTRA_CLANG_ARGS="--sysroot=$GCC -isystem $GCC/xtensa-esp-elf/include -isystem $GCC/lib/gcc/xtensa-esp-elf/16.1.0/include"
export CROSS_COMPILE=xtensa-esp32s3-elf-

set -a; source .env.local; set +a          # 否则 SNTP 静默降级
cargo build --release
```

验收关键字：`P1: SNTP ok`、`DHT11: temperature=...`、`WORK: switched to ...`；
若出现 `DHT11: read failed (Checksum)` 连续 ≥3 次，先查上拉电阻和杜邦线。

---

## 5. 提交前检查清单

- [ ] `bash scripts/check-size.sh` 通过
- [ ] `cargo build --release` 零 warning（linker RWX 警告除外，属已知项）
- [ ] 新增 `unsafe` 都在 `capi.rs`（或写了 `Send` 断言的那两处），且带 `SAFETY:`
- [ ] 没有新增 `static mut`
- [ ] 临界区里没有 SPI/打印/阻塞等待
- [ ] 外部数据（pack、`area`、传感器原始字节）在使用前有校验
- [ ] 新增 > 1 KB 缓冲没有放进 `.bss`，且 `_stack_start - _stack_end` ≥ 80 KB
- [ ] 改了 `draw.py` 的话，`dial.rgb565` 已重新生成并一起提交
- [ ] 改了 UI 结构的话，`ui::apply_work` 的隐藏列表已同步（漏一个就会串到别的作品里）
